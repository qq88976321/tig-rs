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

//! Parsing and formatting of one commit object.

use bstr::ByteSlice;
use gix_hash::ObjectId;

use super::mailmap::Mailmap;
use super::Error;

struct Signature<'a> {
    name: &'a [u8],
    email: &'a [u8],
    /// `<seconds> <time zone>`, as `--date=raw` prints it.
    date: &'a [u8],
}

fn is_number(digits: &[u8]) -> bool {
    /* No leading zero, and small enough for git not to consider it an overflow. */
    matches!(digits, [b'0'] | [b'1'..=b'9', ..]) && digits.len() <= 10 && digits.iter().all(u8::is_ascii_digit)
}

fn is_time_zone(zone: &[u8]) -> bool {
    matches!(zone, [b'+' | b'-', digits @ ..] if digits.len() == 4 && digits.iter().all(u8::is_ascii_digit)) && zone != b"-0000"
}

/// `Name <email> 1234567890 +0100`, in the only form that git does not clean up or complete.
fn parse_signature(line: &[u8]) -> Option<Signature<'_>> {
    let (name, rest) = line.split_once_str(b" <")?;
    let (email, date) = rest.split_once_str(b"> ")?;
    let (seconds, zone) = date.split_once_str(b" ")?;
    let is_clean = |text: &[u8]| {
        !text.is_empty() && text.trim() == text && !text.iter().any(|&c| matches!(c, b'<' | b'>') || c < b' ' || c == 0x7f)
    };

    (is_clean(name) && is_clean(email) && is_number(seconds) && is_time_zone(zone)).then_some(Signature { name, email, date })
}

pub struct Commit<'a> {
    /// The ids behind the `parent` headers.
    pub parents: Vec<&'a [u8]>,
    author: Signature<'a>,
    committer: Signature<'a>,
    message: &'a [u8],
}

fn strip_header<'a>(data: &mut &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let line_end = data.find_byte(b'\n')?;
    let value = data[..line_end].strip_prefix(name)?.strip_prefix(b" ")?;

    *data = &data[line_end + 1..];
    Some(value)
}

/// `None` if the commit has anything that git treats in a special way.
pub fn parse(mut data: &[u8]) -> Option<Commit<'_>> {
    if data.contains(&0) {
        return None;
    }
    let is_id = |id: &[u8]| id.len() == 40 && id.iter().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'));

    is_id(strip_header(&mut data, b"tree")?).then_some(())?;
    let mut parents = Vec::new();
    while let Some(parent) = strip_header(&mut data, b"parent") {
        is_id(parent).then(|| parents.push(parent))?;
    }
    let author = parse_signature(strip_header(&mut data, b"author")?)?;
    let committer = parse_signature(strip_header(&mut data, b"committer")?)?;

    /* Other headers, such as gpgsig with its continuation lines, do not matter, except for: */
    loop {
        let (line, rest) = data.split_once_str(b"\n")?;
        data = rest;
        if line.is_empty() {
            break;
        }
        if line.starts_with(b"encoding ") || line.starts_with(b"author ") || line.starts_with(b"committer ") || line.starts_with(b"parent ") {
            return None;
        }
    }
    Some(Commit { parents, author, committer, message: data })
}

/// The parents of any commit that git accepts.
pub fn parse_parents(data: &[u8]) -> Result<Vec<ObjectId>, Error> {
    const TREE_LINE: usize = "tree ".len() + 41;
    const PARENT_LINE: usize = "parent ".len() + 41;
    fn id(line: &[u8]) -> Option<ObjectId> {
        let (hex, end) = line.split_at(line.len() - 1);
        (end == b"\n").then(|| ObjectId::from_hex(hex).ok()).flatten()
    }

    let (tree, mut rest) = data.split_at_checked(TREE_LINE).filter(|(_, rest)| !rest.is_empty()).ok_or("a bogus commit")?;
    tree.strip_prefix(b"tree ").and_then(id).ok_or("a bogus commit")?;

    let mut parents = Vec::new();
    /* Git takes no notice of a last line that is too short. */
    while rest.len() >= PARENT_LINE && rest.starts_with(b"parent ") {
        let (line, after) = rest.split_at_checked(PARENT_LINE).filter(|(_, after)| !after.is_empty()).ok_or("bad parents")?;
        parents.push(id(&line["parent ".len()..]).ok_or("bad parents")?);
        rest = after;
    }
    Ok(parents)
}

fn is_space(c: &u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

/// `%s`: the lines of the first paragraph, joined with blanks.
fn push_subject(out: &mut Vec<u8>, message: &[u8]) {
    let trim_end = |line: &'_ [u8]| line.len() - line.iter().rev().take_while(|c| is_space(c)).count();
    let lines = message.split(|&c| c == b'\n').map(|line| &line[..trim_end(line)]);

    for (index, line) in lines.skip_while(|line| line.is_empty()).take_while(|line| !line.is_empty()).enumerate() {
        if index > 0 {
            out.push(b' ');
        }
        out.extend_from_slice(line);
    }
}

fn push_signature(out: &mut Vec<u8>, signature: &Signature<'_>, mailmap: &Mailmap) {
    let (name, email) = mailmap.resolve(signature.name, signature.email);

    out.extend_from_slice(name);
    out.extend_from_slice(b" <");
    out.extend_from_slice(email);
    out.extend_from_slice(b"> ");
    out.extend_from_slice(signature.date);
}

/// Append the commit in the format of the main view.  Returns false, with an unspecified part
/// of it appended, if git has to do it.
pub fn format(out: &mut Vec<u8>, id: ObjectId, data: &[u8], mailmap: &Mailmap) -> bool {
    let Some(commit) = parse(data) else { return false };

    out.extend_from_slice(b"commit > ");
    out.extend_from_slice(id.to_string().as_bytes());
    out.push(b' ');
    for (index, parent) in commit.parents.iter().enumerate() {
        if index > 0 {
            out.push(b' ');
        }
        out.extend_from_slice(parent);
    }
    out.push(0);
    push_signature(out, &commit.author, mailmap);
    out.push(0);
    push_signature(out, &commit.committer, mailmap);
    out.push(0);
    push_subject(out, commit.message);
    out.extend_from_slice(b"\0\x03");
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789012345678901234567890123456789";

    fn commit(headers: &str, message: &str) -> Vec<u8> {
        format!("tree {ID}\n{headers}author A <a@b> 1 +0000\ncommitter C <c@d> 2 -0130\n{message}").into_bytes()
    }

    fn formatted(data: &[u8]) -> Option<String> {
        let mut out = Vec::new();
        format(&mut out, ObjectId::from_hex(ID.as_bytes()).unwrap(), data, &Mailmap::default()).then(|| String::from_utf8(out).unwrap())
    }

    #[test]
    fn formats_plain_commits() {
        let data = commit(&format!("parent {ID}\nparent {ID}\n"), "gpgsig x\n y\n\n\n one \ntwo\n\nthree\n");
        assert_eq!(formatted(&data).unwrap(), format!("commit > {ID} {ID} {ID}\0A <a@b> 1 +0000\0C <c@d> 2 -0130\0 one two\0\x03"));
    }

    #[test]
    fn leaves_unusual_commits_to_git() {
        for message in ["encoding latin1\n\nx", "author B <b@b> 1 +0000\n\nx", "\nx\0y", "no end of the headers"] {
            assert_eq!(formatted(&commit("", message)), None, "{message:?}");
        }
        for author in ["A <a@b> 01 +0000", "A <a@b> 1 -0000", "A <a@b> 1 +00", " <a@b> 1 +0000", "A <a@b>", "A <a@b > 1 +0000", "A <a@b> 12345678901 +0000"] {
            let data = format!("tree {ID}\nauthor {author}\ncommitter C <c@d> 2 +0000\n\nx");
            assert_eq!(formatted(data.as_bytes()), None, "{author:?}");
        }
    }

    #[test]
    fn parents_are_checked_as_in_git() {
        let parents = |text: String| parse_parents(text.as_bytes()).map(|parents| parents.len()).ok();
        assert_eq!(parents(format!("tree {ID}\nx")), Some(0));
        assert_eq!(parents(format!("tree {ID}\nparent {ID}\nparent {ID}\nx")), Some(2));
        for wrong in [format!("tree {ID}\n"), format!("tree {ID}\nparent {ID}\n"), format!("tree {ID}\nparent {ID} \nx"), "tree\n".into(), "".into()] {
            assert_eq!(parents(wrong.clone()), None, "{wrong:?}");
        }
    }
}
