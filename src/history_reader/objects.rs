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

//! Commit objects, read as strictly as git does.

use std::cell::Cell;
use std::path::PathBuf;

use gix_hash::ObjectId;
use gix_object::Kind;
use gix_pack::Find;

use super::repository::Repository;
use super::Error;

/// Git accepts no longer header of a loose object.
const MAX_LOOSE_HEADER: usize = 32;

/// A commit of this size is left to git, not to allocate whatever a damaged object claims.
const MAX_COMMIT: usize = 64 * 1024 * 1024;

/// For one thread; clone it for others.
#[derive(Clone)]
pub struct Objects {
    directories: Vec<PathBuf>,
    packs: Vec<gix_odb::HandleArc>,
    /// Where the last commit was, so probably the next one, too.
    last_was_loose: Cell<bool>,
}

/// The contents of a commit in the file of a loose object.  There has to be nothing after it.
fn unpack_loose_commit(file: &[u8]) -> Option<Vec<u8>> {
    let mut inflate = gix_zlib::Inflate::default();
    let mut start = [0; MAX_LOOSE_HEADER];
    let (_, _, len) = inflate.once(file, &mut start).ok()?;
    let header = &start[..start[..len].iter().position(|&c| c == 0)?];
    let size = header.strip_prefix(b"commit ")?;

    if size.is_empty() || !size.iter().all(u8::is_ascii_digit) || (size.len() > 1 && size[0] == b'0') {
        return None;
    }
    let size = std::str::from_utf8(size).ok()?.parse::<usize>().ok().filter(|&size| size <= MAX_COMMIT)?;
    let total = header.len() + 1 + size;
    let mut object = vec![0; total + 1];

    inflate.reset();
    let (status, consumed, produced) = inflate.once(file, &mut object).ok()?;
    if status != gix_zlib::Status::StreamEnd || consumed != file.len() || produced != total {
        return None;
    }
    object.truncate(total);
    object.drain(..header.len() + 1);
    Some(object)
}

impl Objects {
    pub fn open(repository: &Repository) -> Result<Objects, Error> {
        let mut packs = Vec::new();
        for directory in &repository.object_directories {
            let store = gix_odb::at(directory, gix_hash::Kind::Sha1)?.into_arc()?;
            packs.push(store);
        }
        Ok(Objects { directories: repository.object_directories.clone(), packs, last_was_loose: Cell::new(true) })
    }

    fn loose_paths(&self, id: ObjectId) -> impl Iterator<Item = PathBuf> + '_ {
        let hex = id.to_string();
        self.directories.iter().map(move |directory| directory.join(&hex[..2]).join(&hex[2..]))
    }

    pub fn has(&self, id: ObjectId) -> bool {
        let is_loose = || self.loose_paths(id).any(|path| path.exists());
        let is_packed = || self.packs.iter().any(|store| store.contains(&id));

        // Both branches give the same answer; the likelier place is searched first.
        #[allow(clippy::if_same_then_else)]
        if self.last_was_loose.get() { is_loose() || is_packed() } else { is_packed() || is_loose() }
    }

    fn read_loose(&self, id: ObjectId) -> Result<Option<Vec<u8>>, Error> {
        for path in self.loose_paths(id) {
            match std::fs::read(path) {
                Ok(file) => return unpack_loose_commit(&file).map(Some).ok_or_else(|| format!("the loose object {id}").into()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(None)
    }

    fn read_packed(&self, id: ObjectId) -> Result<Option<Vec<u8>>, Error> {
        let mut data = Vec::new();
        for store in &self.packs {
            let (kind, is_packed) = match store.try_find(&id, &mut data).map_err(|error| error.to_string())? {
                Some((object, location)) => (object.kind, location.is_some()),
                None => continue,
            };
            if is_packed {
                return if kind == Kind::Commit { Ok(Some(data)) } else { Err(format!("{id} is not a commit").into()) };
            }
        }
        Ok(None)
    }

    pub fn read_commit(&self, id: ObjectId) -> Result<Vec<u8>, Error> {
        if self.last_was_loose.get() {
            if let Some(data) = self.read_loose(id)? {
                return Ok(data);
            }
        }
        if let Some(data) = self.read_packed(id)? {
            self.last_was_loose.set(false);
            return Ok(data);
        }
        self.last_was_loose.set(true);
        self.read_loose(id)?.ok_or_else(|| format!("{id} is missing").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zlib stream with a single block that is not compressed.
    fn stored(data: &[u8]) -> Vec<u8> {
        let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), &c| ((a + c as u32) % 65521, (b + a + c as u32) % 65521));
        let len = data.len() as u16;
        [&[0x78, 0x01, 1][..], &len.to_le_bytes(), &(!len).to_le_bytes(), data, &((b << 16) | a).to_be_bytes()].concat()
    }

    #[test]
    fn loose_commits_have_to_be_exact() {
        let file = stored(b"commit 5\0hello");

        assert_eq!(unpack_loose_commit(&file).as_deref(), Some(&b"hello"[..]));
        assert_eq!(unpack_loose_commit(&file[..file.len() - 1]), None);
        assert_eq!(unpack_loose_commit(&[&file[..], b"x"].concat()), None);
        for wrong in ["commit 4\0hello", "commit 6\0hello", "commit 05\0hello", "commit +5\0hello", "commit \0", "blob 5\0hello", "commit 5hello", ""] {
            assert_eq!(unpack_loose_commit(&stored(wrong.as_bytes())), None, "{wrong:?}");
        }
    }
}
