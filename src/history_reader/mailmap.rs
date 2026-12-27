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

//! git's mailmap.c.  There is a crate, gix-mailmap, but it changes the case of emails that are not
//! mapped to another email, and ignores blanks around the emails of the file.

use std::collections::HashMap;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use super::repository::Repository;
use super::Error;

#[derive(Default, Clone)]
struct Identity {
    name: Option<Vec<u8>>,
    email: Option<Vec<u8>>,
}

#[derive(Default)]
struct Entry {
    any_name: Identity,
    by_name: HashMap<Vec<u8>, Identity>,
}

/// Keys are in lower case.
#[derive(Default)]
pub struct Mailmap(HashMap<Vec<u8>, Entry>);

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

/// `Name <email>` at the start of `text`: the name, the email and what follows.
fn parse_identity(text: &[u8], allow_empty_email: bool) -> Option<(Option<&[u8]>, &[u8], &[u8])> {
    let left = text.iter().position(|&c| c == b'<')?;
    let right = left + 1 + text[left + 1..].iter().position(|&c| c == b'>')?;
    if !allow_empty_email && right == left + 1 {
        return None;
    }
    let start = text[..left].iter().position(|&c| !is_space(c)).unwrap_or(left);
    let end = text[..left].iter().rposition(|&c| !is_space(c)).map_or(start, |last| last + 1);

    Some(((start < end).then_some(&text[start..end]), &text[left + 1..right], &text[right + 1..]))
}

/// Git reads the file with fgets(), so a long line is several, and takes these for C strings.
const MAX_LINE: usize = 1023;

fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    let until_nul = |line: &[u8]| line.iter().position(|&c| c == 0).unwrap_or(line.len());

    text.split_inclusive(|&c| c == b'\n').flat_map(|line| line.chunks(MAX_LINE)).map(move |line| &line[..until_nul(line)])
}

/// `None` if there is no such file.
fn read_file(path: &Path, flags: i32) -> Result<Option<Vec<u8>>, Error> {
    let mut text = Vec::new();
    match std::fs::OpenOptions::new().read(true).custom_flags(flags).open(path) {
        Ok(mut file) => file.read_to_end(&mut text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    Ok(Some(text))
}

impl Mailmap {
    pub fn load(repository: &Repository) -> Result<Mailmap, Error> {
        let mut mailmap = Mailmap::default();
        let in_worktree = repository.worktree.join(".mailmap");

        /* Git does not follow a symbolic link there. */
        if !in_worktree.is_symlink() {
            mailmap.add(&read_file(&in_worktree, libc::O_NOFOLLOW)?.unwrap_or_default());
        }
        if let Some(path) = &repository.mailmap_file {
            mailmap.add(&read_file(path, 0)?.unwrap_or_default());
        }
        Ok(mailmap)
    }

    pub fn add(&mut self, text: &[u8]) {
        for line in lines(text).filter(|line| !line.starts_with(b"#")) {
            let Some((name, email, rest)) = parse_identity(line, false) else { continue };
            let (old_name, old_email) = match parse_identity(rest, true) {
                Some((name, email, _)) => (name, Some(email)),
                None => (None, None),
            };
            let new = Identity { name: name.map(<[u8]>::to_vec), email: old_email.is_some().then(|| email.to_vec()) };
            let entry = self.0.entry(old_email.unwrap_or(email).to_ascii_lowercase()).or_default();

            match old_name {
                Some(old_name) => {
                    entry.by_name.insert(old_name.to_ascii_lowercase(), new);
                }
                None => {
                    entry.any_name.name = new.name.or(entry.any_name.name.take());
                    entry.any_name.email = new.email.or(entry.any_name.email.take());
                }
            }
        }
    }

    pub fn resolve<'a>(&'a self, name: &'a [u8], email: &'a [u8]) -> (&'a [u8], &'a [u8]) {
        if self.0.is_empty() {
            return (name, email);
        }
        let Some(entry) = self.0.get(&email.to_ascii_lowercase()) else { return (name, email) };
        let new = entry.by_name.get(&name.to_ascii_lowercase()).unwrap_or(&entry.any_name);

        (new.name.as_deref().unwrap_or(name), new.email.as_deref().unwrap_or(email))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(mailmap: &str, name: &str, email: &str) -> String {
        let mut map = Mailmap::default();
        map.add(mailmap.as_bytes());
        let (name, email) = map.resolve(name.as_bytes(), email.as_bytes());
        format!("{} <{}>", String::from_utf8_lossy(name), String::from_utf8_lossy(email))
    }

    #[test]
    fn entries_replace_name_and_email() {
        assert_eq!(resolve("New <a@b>\n", "Old", "A@b"), "New <A@b>");
        assert_eq!(resolve("<new@b> <a@b>\n", "Old", "a@B"), "Old <new@b>");
        assert_eq!(resolve("New <new@b> OLD <a@b>\nOther <a@b>\n", "old", "a@b"), "New <new@b>");
        assert_eq!(resolve("# New <a@b>\n< a@b> <a@b >\n", "Old", "a@b"), "Old <a@b>");
    }

    #[test]
    fn long_lines_and_nul_are_read_as_in_git() {
        let filler = "x".repeat(MAX_LINE);
        assert_eq!(resolve(&format!("#{filler}New <a@b>\n"), "Old", "a@b"), "xNew <a@b>");
        assert_eq!(resolve("New\0 <a@b>\n", "Old", "a@b"), "Old <a@b>");
    }
}
