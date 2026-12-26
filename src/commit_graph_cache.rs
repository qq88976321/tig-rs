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

//! The `commit-graph-cache` option: a git commit-graph kept in the user's cache directory.
//!
//! `git log --topo-order` prints nothing before it has walked the whole history, unless the
//! repository has a commit-graph (see gitformat-commit-graph(5)).  Cloning does not create
//! one.  Tig can, without writing to the repository: git also reads the commit-graphs of
//! alternate object directories, so the cache is laid out as one and passed to git in
//! `$GIT_ALTERNATE_OBJECT_DIRECTORIES`.
//!
//! An outdated cache is harmless.  Commits are looked up by their id, which determines their
//! content, and git reads those that are missing from the repository as usual.

use std::ffi::OsStr;
use std::fs::{DirBuilder, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::io::{io_done, io_exec, io_run_buf, Io, IO_BG};
use crate::options::opt;
use crate::string::{getenv, BString};
use crate::tig::SIZEOF_STR;
use crate::util::Global;

/// Below this git walks the history so fast that a cache is not worth its space.
const MIN_COMMITS: usize = 10_000;

const ALTERNATES_VARIABLE: &str = "GIT_ALTERNATE_OBJECT_DIRECTORIES";

/// <https://bford.info/cachedir/>: tells backup tools to skip the directory.
const CACHEDIR_TAG: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55\n\
    # This directory holds caches of tig-rs. It can be deleted at any time.\n";

/// Exists in the object directory of the cache while it is written, and afterwards if that took
/// too long.
const UNFINISHED: &str = "unfinished";

/// How long an unfinished write keeps tig from trying again.
const RETRY_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// `--split` makes git add the new commits to the existing files, which takes a fraction of a
/// second.  The first write can take longer than tig runs, so nobody waits for it.
///
/// The time limit is there because git (2.56 at least) never finishes if the history has a
/// commit whose date is close to or above 2^64, or negative.
const WRITE_COMMAND: &str = "{ : > \"$1/unfinished\"; \
    nice timeout 10m git commit-graph write --reachable --split --no-progress --object-dir=\"$1\"; \
    [ $? = 124 ] || rm -f \"$1/unfinished\"; } >/dev/null 2>&1 &";

/// Runs `$1` with the argument `$2` in a session of its own, where there is a setsid command,
/// so that closing the terminal does not end it.  This comes before `$1` goes to the
/// background: tig may exit, and the terminal close, as soon as that has happened.
const DETACH_COMMAND: &str = "$(command -v setsid) sh -c \"$1\" sh \"$2\"";

struct Cache {
    /// `$XDG_CACHE_HOME/tig-rs`
    root: PathBuf,
    /// The alternate object directory of this repository, somewhere below `root`.
    objects: PathBuf,
}

fn absolute_path(value: Option<&[u8]>) -> Option<PathBuf> {
    value.map(|value| PathBuf::from(OsStr::from_bytes(value))).filter(|path| path.is_absolute())
}

/// The XDG base directory specification asks to ignore relative paths.
fn cache_root(xdg_cache_home: Option<&[u8]>, home: Option<&[u8]>) -> Option<PathBuf> {
    absolute_path(xdg_cache_home).or_else(|| Some(absolute_path(home)?.join(".cache"))).map(|base| base.join("tig-rs"))
}

fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| (hash ^ byte as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// A directory name that is unique for the object directory and shows people which repository
/// it belongs to: `/src/linux/.git/objects` gives `linux-<hash>`.
fn cache_name(repo_objects: &Path) -> String {
    let git_dir = repo_objects.parent().unwrap_or(repo_objects);
    let repo = if git_dir.file_name() == Some(OsStr::new(".git")) { git_dir.parent().unwrap_or(git_dir) } else { git_dir };
    let name = repo.file_name().unwrap_or_default().to_string_lossy();
    let name = name.replace(|c: char| !c.is_ascii_alphanumeric() && !"._-".contains(c), "_");

    format!("{name}-{:016x}", fnv1a(repo_objects.as_os_str().as_bytes()))
}

fn has_commit_graph(objects: &Path) -> bool {
    objects.join("info/commit-graph").exists() || objects.join("info/commit-graphs/commit-graph-chain").exists()
}

/// `$GIT_ALTERNATE_OBJECT_DIRECTORIES` is a list with quoting rules of its own.
fn is_plain_list_item(path: &Path) -> bool {
    !path.as_os_str().as_bytes().iter().any(|c| matches!(c, b':' | b'"' | b'\n'))
}

fn find_cache() -> Option<Cache> {
    let mut repo_objects = BString::new();

    if !io_run_buf(&["git", "rev-parse", "--git-path", "objects"], &mut repo_objects, SIZEOF_STR, None, false) {
        return None;
    }

    let repo_objects = Path::new(OsStr::from_bytes(&repo_objects)).canonicalize().ok()?;
    let root = cache_root(getenv("XDG_CACHE_HOME"), getenv("HOME"))?;
    let objects = root.join("commit-graphs").join(cache_name(&repo_objects)).join("objects");

    (!has_commit_graph(&repo_objects) && is_plain_list_item(&objects)).then_some(Cache { root, objects })
}

/// The cache of the repository; `None` if it is turned off, not possible, or not needed as the
/// repository has a commit-graph of its own.
fn cache() -> Option<&'static Cache> {
    static CACHE: Global<Option<Option<Cache>>> = Global::new(None);

    if !opt().commit_graph_cache {
        return None;
    }
    CACHE.get().get_or_insert_with(find_cache).as_ref()
}

fn alternates_variable(cache: &Cache) -> BString {
    let mut variable = format!("{ALTERNATES_VARIABLE}=").into_bytes();

    if let Some(alternates) = getenv(ALTERNATES_VARIABLE).filter(|alternates| !alternates.is_empty()) {
        variable.extend_from_slice(alternates);
        variable.push(b':');
    }
    variable.extend_from_slice(cache.objects.as_os_str().as_bytes());
    variable
}

/// The environment variables that make git read the cache, if there is one.
pub fn commit_graph_cache_env() -> Vec<BString> {
    cache().filter(|cache| has_commit_graph(&cache.objects)).map(alternates_variable).into_iter().collect()
}

fn create_cache_dirs(cache: &Cache) -> std::io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(cache.objects.join("info"))?;
    builder.create(cache.objects.join("pack"))?;

    match OpenOptions::new().write(true).create_new(true).open(cache.root.join("CACHEDIR.TAG")) {
        Ok(mut tag) => tag.write_all(CACHEDIR_TAG),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// Is another tig writing the cache, or did that take too long recently?
fn is_unfinished(cache: &Cache) -> bool {
    let started = cache.objects.join(UNFINISHED).metadata().and_then(|marker| marker.modified());

    started.is_ok_and(|started| started.elapsed().is_ok_and(|age| age < RETRY_AFTER))
}

/// Create the cache or bring it up to date in the background, once per session.  To be called
/// when `commits` commits have been loaded.
pub fn update_commit_graph_cache(commits: usize) {
    static UPDATED: Global<bool> = Global::new(false);

    let Some(cache) = cache() else { return };
    let is_worthwhile = commits >= MIN_COMMITS || has_commit_graph(&cache.objects);

    if !is_worthwhile || std::mem::replace(UPDATED.get(), true) || is_unfinished(cache) || create_cache_dirs(cache).is_err() {
        return;
    }

    let mut io = Io::new();
    let argv = [b"sh", b"-c", DETACH_COMMAND.as_bytes(), b"sh", WRITE_COMMAND.as_bytes(), cache.objects.as_os_str().as_bytes()];
    if io_exec(&mut io, IO_BG, None, &[alternates_variable(cache)], &argv, -1) {
        io_done(&mut io);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_root_follows_xdg() {
        let root = |xdg: Option<&str>, home: Option<&str>| cache_root(xdg.map(str::as_bytes), home.map(str::as_bytes));

        assert_eq!(root(Some("/xdg"), Some("/home/me")), Some("/xdg/tig-rs".into()));
        for unusable in [None, Some(""), Some("relative")] {
            assert_eq!(root(unusable, Some("/home/me")), Some("/home/me/.cache/tig-rs".into()));
            assert_eq!(root(unusable, unusable), None);
        }
    }

    #[test]
    fn cache_names_are_readable_and_unique() {
        let name = |path: &str| cache_name(Path::new(path));

        assert!(name("/src/linux/.git/objects").starts_with("linux-"));
        assert!(name("/srv/git/tig.git/objects").starts_with("tig.git-"));
        assert!(name("/src/a b:c/.git/objects").starts_with("a_b_c-"));
        assert_ne!(name("/a/linux/.git/objects"), name("/b/linux/.git/objects"));
    }
}
