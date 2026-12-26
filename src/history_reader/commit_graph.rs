// Copyright (c) 2026 qq88976321
//
// This program is free software; you can redistribute it and/or
// modify it under the terms of the GNU General Public License as
// published by the Free Software Foundation; either version 2 of
// the License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.

//! The commit-graph, and the checksums of the files that git computes from the objects.

use std::io::Read;
use std::path::{Path, PathBuf};

use gix_commitgraph::Graph;
use gix_hash::Kind;

use super::repository::Repository;
use super::Error;

const CHECKED_FIRST: u64 = 256 * 1024;

#[derive(Default)]
pub struct IndexFiles {
    /// Where the commit-graph is, if there is one.
    info_directory: Option<PathBuf>,
    /// Commit-graphs and multi-pack-indexes.
    paths: Vec<PathBuf>,
}

/// Each file ends with the checksum of what is before it.
fn has_valid_checksum(path: &Path) -> Result<bool, Error> {
    let mut file = std::fs::File::open(path)?;
    let mut left = file.metadata()?.len().saturating_sub(Kind::Sha1.len_in_bytes() as u64);
    let mut hasher = gix_hash::hasher(Kind::Sha1);
    let mut buffer = vec![0; 64 * 1024];

    while left > 0 {
        let len = left.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..len])?;
        hasher.update(&buffer[..len]);
        left -= len as u64;
    }
    let mut checksum = Vec::new();
    file.read_to_end(&mut checksum)?;
    Ok(hasher.try_finalize().map_err(|error| error.to_string())?.as_slice() == checksum)
}

/// Every commit has to come after its parents.  Git 2.43, for one, writes files in which that
/// is not so, if there are dates after 2106.
fn is_consistent(graph: &Graph) -> Result<bool, Error> {
    let has_dates = graph.corrected_commit_dates_available();

    for commit in graph.iter_commits() {
        for parent in commit.iter_parents() {
            let parent = graph.commit_at(parent.map_err(|error| error.to_string())?);
            if generation(&parent, has_dates)? >= generation(&commit, has_dates)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// A number that is higher than those of all ancestors.  Corrected dates need far fewer commits to
/// be looked at than the distance from the root, as in git.
pub fn generation(commit: &gix_commitgraph::file::Commit<'_>, has_dates: bool) -> Result<u64, Error> {
    if has_dates {
        commit.corrected_commit_date().map_err(|error| error.to_string())?.ok_or_else(|| "a commit-graph without dates".into())
    } else {
        Ok(commit.generation().into())
    }
}

impl IndexFiles {
    pub fn find(repository: &Repository) -> Result<IndexFiles, Error> {
        let mut files = IndexFiles::default();

        if repository.may_have_commit_graph {
            files.find_commit_graph(repository)?;
        }
        let pack_indexes = repository.object_directories.iter().map(|directory| directory.join("pack/multi-pack-index"));
        files.paths.extend(pack_indexes.filter(|path| path.exists()));
        Ok(files)
    }

    /// Git uses the first commit-graph in any of the object directories.
    fn find_commit_graph(&mut self, repository: &Repository) -> Result<(), Error> {
        for directory in &repository.object_directories {
            let info = directory.join("info");
            let single = info.join("commit-graph");
            let parts = info.join("commit-graphs");

            if single.exists() {
                self.info_directory = Some(info);
                self.paths.push(single);
                return Ok(());
            }
            match std::fs::read_to_string(parts.join("commit-graph-chain")) {
                Ok(chain) => {
                    self.info_directory = Some(info);
                    self.paths.extend(chain.lines().map(|hash| parts.join(format!("graph-{hash}.graph"))));
                    return Ok(());
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    /// The commit-graph, if there is a usable one.
    pub fn open_commit_graph(&self) -> Result<Option<Graph>, Error> {
        let Some(info) = &self.info_directory else { return Ok(None) };
        let graph = gix_commitgraph::at(info, Kind::Sha1, None).map_err(|error| error.to_string())?;

        /* Without generations the order would need the whole history first. */
        if !graph.generation_numbers_available() || (self.are_small() && !is_consistent(&graph).unwrap_or(false)) {
            return Ok(None);
        }
        Ok(Some(graph))
    }

    /// Whether there is time to look at everything before the first commit is printed.
    pub fn are_small(&self) -> bool {
        self.paths.iter().filter_map(|path| path.metadata().ok()).map(|metadata| metadata.len()).sum::<u64>() <= CHECKED_FIRST
    }

    /// Git does not do this, but it is the only way to notice that dates are wrong, which can
    /// change the order of the commits.
    pub fn check(&self) -> Result<(), Error> {
        for path in &self.paths {
            if !has_valid_checksum(path)? {
                return Err(format!("the checksum of {}", path.display()).into());
            }
        }
        Ok(())
    }
}
