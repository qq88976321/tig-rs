//! parse.c / parse.h — parsing of git output fragments; path and author caches.

use crate::string::{BString, Rev};
use crate::util::{Ident, Time};

/// `struct chunk_header_position`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ChunkHeaderPosition {
    pub position: u64,
    pub lines: u64,
}

/// `struct chunk_header`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ChunkHeader {
    pub old: ChunkHeaderPosition,
    pub new: ChunkHeaderPosition,
}

pub fn parse_chunk_header(header: &mut ChunkHeader, line: &[u8]) -> bool {
    todo!("parse_chunk_header")
}

pub fn parse_chunk_lineno(lineno: &mut u64, chunk: &[u8], marker: i32) -> bool {
    todo!("parse_chunk_lineno")
}

/// `struct blame_commit`.
#[derive(Clone, Debug, Default)]
pub struct BlameCommit {
    /// SHA1 ID.
    pub id: Rev,
    /// First line of the commit message (`char title[128]`: keep to 127 bytes).
    pub title: BString,
    /// Author of the commit.
    pub author: Option<&'static Ident>,
    /// Date from the author ident.
    pub author_time: Time,
    /// Committer.
    pub committer: Option<&'static Ident>,
    /// Date from the committer ident.
    pub commit_time: Time,
    /// Name of file (from the `get_path()` cache).
    pub filename: Option<&'static [u8]>,
    /// Parent/previous SHA1 ID.
    pub parent_id: Rev,
    /// Parent/previous name of file.
    pub parent_filename: Option<&'static [u8]>,
}

/// `struct blame_header`.
#[derive(Clone, Copy, Debug, Default)]
pub struct BlameHeader {
    /// SHA1 ID.
    pub id: Rev,
    pub orig_lineno: usize,
    pub lineno: usize,
    pub group: usize,
}

pub fn parse_blame_header(header: &mut BlameHeader, text: &[u8]) -> bool {
    todo!("parse_blame_header")
}

/// C `parse_blame_info(commit, author, committer, line)`: `author`/`committer` are the
/// caller's scratch buffers (`char[SIZEOF_STR]`) that collect the ident between the
/// `author`/`author-mail`/`author-time`... lines.  Returns true on the `filename` line
/// (commit info complete).
pub fn parse_blame_info(commit: &mut BlameCommit, author: &mut BString, committer: &mut BString, line: &[u8]) -> bool {
    todo!("parse_blame_info")
}

/// Parse author lines where the name may be empty:
///	author  <email@address.tld> 1138474660 +0100
///
/// C modifies `ident` in place; here it is only read.  `author`/`time` `None` are C `NULL`.
pub fn parse_author_line(ident: &[u8], author: Option<&mut Option<&'static Ident>>, time: Option<&mut Time>) {
    todo!("parse_author_line")
}

pub fn parse_size(text: &[u8]) -> usize {
    todo!("parse_size")
}

/*
 * Caches.
 */

/// C `get_path(path)`: the interned copy of `path` (lives for the rest of the program).
pub fn get_path(path: &[u8]) -> &'static [u8] {
    todo!("get_path")
}

/// C `get_author(name, email)`: the interned ident.
pub fn get_author(name: &[u8], email: &[u8]) -> &'static Ident {
    todo!("get_author")
}

/// Number of leading `@` characters.
#[inline]
pub fn chunk_header_marker_length(data: &[u8]) -> u32 {
    data.iter().take_while(|&&c| c == b'@').count() as u32
}
