// Copyright (c) 2006-2026 Jonas Fonseca <jonas.fonseca@gmail.com>
// Modified: ported from C to Rust for tig-rs by qq88976321, 2026-12-25.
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

//! parse.c / parse.h — parsing of git output fragments; path and author caches.

use crate::string::{atoi, atol, cstr, isdigit, isspace, memchr, strchr, string_copy_rev, string_ncopy, string_ncopy_do, strtoul, BString, Rev};
use crate::repo::repo_sizeof_rev;
use crate::tig::SIZEOF_STR;
use crate::util::{unknown_ident, Global, Ident, Time};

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

pub fn parse_size(text: &[u8]) -> usize {
    let mut size: usize = 0;
    let mut pos = 0;

    while pos < text.len() && text[pos] == b' ' {
        pos += 1;
    }

    while pos < text.len() && isdigit(text[pos]) {
        size = size.wrapping_mul(10).wrapping_add((text[pos] - b'0') as usize);
        pos += 1;
    }

    size
}

/*
 * Parsing of ident lines.
 */

#[inline]
fn parse_timesec(time: &mut Time, sec: &[u8]) {
    time.sec = atol(sec) as libc::time_t;
}

/// `zone` is the `+0700` text.  C reads five bytes unconditionally; bytes past the end of
/// the slice read as NUL here.
#[inline]
fn parse_timezone(time: &mut Time, zone: &[u8]) {
    let at = |pos: usize| zone.get(pos).copied().unwrap_or(0) as i8 as i64;
    let mut tz: i64;

    tz = (b'0' as i64 - at(1)) * 60 * 60 * 10;
    tz += (b'0' as i64 - at(2)) * 60 * 60;
    tz += (b'0' as i64 - at(3)) * 60 * 10;
    tz += (b'0' as i64 - at(4)) * 60;

    if at(0) == b'-' as i64 {
        tz = -tz;
    }

    time.tz = tz as i32;
    time.sec = time.sec.wrapping_sub(tz as libc::time_t);
}

/// C `string_trim()` of a string without NULs: no leading blanks, no trailing blanks.
#[inline]
fn trim_ident(mut text: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = text {
        if !isspace(*first) {
            break;
        }
        text = rest;
    }
    /* string_trim_end() never shortens below one byte; the first byte is not a blank. */
    while let [rest @ .., last] = text {
        if !isspace(*last) {
            break;
        }
        text = rest;
    }
    text
}

/// Scratch copy of the ident line for [`parse_author_line`] (C edits the line in place).
static IDENT_BUF: Global<BString> = Global::new(Vec::new());

/// C `string_trim_end()` on the NUL-terminated string starting at `start` in `buf`.
#[inline]
fn trim_end_in_place(buf: &mut [u8], start: usize) {
    let mut len = cstr(&buf[start..]).len();

    while len > 1 && isspace(buf[start + len - 1]) {
        len -= 1;
        buf[start + len] = 0;
    }
}

/// C `string_trim()` on the NUL-terminated string starting at `start` in `buf`; returns the
/// offset of the trimmed string.
#[inline]
fn trim_in_place(buf: &mut [u8], mut start: usize) -> usize {
    while isspace(buf[start]) {
        start += 1;
    }
    trim_end_in_place(buf, start);
    start
}

/// Parse author lines where the name may be empty:
/// `author  <email@address.tld> 1138474660 +0100`
///
/// C modifies `ident` in place; here it is only read.  `author`/`time` `None` are C `NULL`.
pub fn parse_author_line(ident: &[u8], author: Option<&mut Option<&'static Ident>>, time: Option<&mut Time>) {
    /* The common, well-formed line (`name <email> time zone`) needs no copy: the two NULs C
     * writes at `<` and `>` just delimit the name and the email. */
    let line = cstr(ident);
    if let Some(nameend) = memchr(line, b'<') {
        if memchr(&line[..nameend], b'>').is_none() {
            if let Some(emaillen) = memchr(&line[nameend + 1..], b'>') {
                let emailend = nameend + 1 + emaillen;

                if let Some(author) = author {
                    let mut name = trim_ident(&line[..nameend]);
                    let mut email = trim_ident(&line[nameend + 1..emailend]);

                    if name.is_empty() {
                        name = if !email.is_empty() { email } else { unknown_ident().name };
                    }
                    if email.is_empty() {
                        email = if !name.is_empty() { name } else { unknown_ident().email };
                    }

                    *author = Some(get_author(name, email));
                }

                /* Parse epoch and timezone */
                if let Some(time) = time {
                    if line.get(emailend + 1) == Some(&b' ') {
                        let secs = &line[emailend + 2..];
                        let zone = memchr(secs, b' ');

                        parse_timesec(time, secs);

                        if let Some(zone) = zone {
                            if secs.len() - zone == " +0700".len() {
                                parse_timezone(time, &secs[zone + 1..]);
                            }
                        }
                    }
                }
                return;
            }
        }
    }

    /* Work on a NUL-terminated copy so that the C code can be followed literally. */
    let buf = IDENT_BUF.get();
    buf.clear();
    buf.extend_from_slice(cstr(ident));
    buf.push(0);

    let nameend = strchr(buf, b'<');
    let emailend = strchr(buf, b'>');
    let unknown = unknown_ident();

    if let (Some(nameend), Some(emailend)) = (nameend, emailend) {
        buf[nameend] = 0;
        buf[emailend] = 0;
    }
    let name_pos = trim_in_place(buf, 0);
    let email_pos = nameend.map(|nameend| trim_in_place(buf, nameend + 1));

    if let Some(author) = author {
        let mut name = cstr(&buf[name_pos..]);
        let mut email: &[u8] = match email_pos {
            Some(email_pos) => cstr(&buf[email_pos..]),
            None => b"",
        };

        if name.is_empty() {
            name = if !email.is_empty() { email } else { unknown.name };
        }
        if email.is_empty() {
            email = if !name.is_empty() { name } else { unknown.email };
        }

        *author = Some(get_author(name, email));
    }

    /* Parse epoch and timezone */
    if let (Some(time), Some(emailend)) = (time, emailend) {
        if buf[emailend + 1] == b' ' {
            let secs = cstr(&buf[emailend + 2..]);
            let zone = strchr(secs, b' ');

            parse_timesec(time, secs);

            if let Some(zone) = zone {
                if secs.len() - zone == " +0700".len() {
                    parse_timezone(time, &secs[zone + 1..]);
                }
            }
        }
    }
}

/*
 * Blame.
 */

/// C `parse_number(&pos, &number)`: `*pos` is an offset into `text`, `None` for C `NULL`.
fn parse_number(text: &[u8], posref: &mut Option<usize>, number: &mut usize) -> bool {
    let pos = posref.take().unwrap() + 1;
    let pos = match strchr(text.get(pos..).unwrap_or(b""), b' ') {
        Some(offset) => pos + offset,
        None => return false,
    };

    if !text.get(pos + 1).is_some_and(|&c| isdigit(c)) {
        return false;
    }
    *number = atoi(&text[pos + 1..]) as usize;

    *posref = Some(pos);
    true
}

pub fn parse_blame_header(header: &mut BlameHeader, text: &[u8]) -> bool {
    let text = cstr(text);
    let sizeof_rev = repo_sizeof_rev();
    let mut pos = Some(sizeof_rev - 2);

    if text.len() <= sizeof_rev || text[sizeof_rev - 1] != b' ' {
        return false;
    }

    string_copy_rev(&mut header.id, text);

    if !parse_number(text, &mut pos, &mut header.orig_lineno) || !parse_number(text, &mut pos, &mut header.lineno) {
        return false;
    }
    if !parse_number(text, &mut pos, &mut header.group) {
        header.group = 0;
    }

    true
}

#[inline]
fn match_blame_header(name: &str, line: &mut &[u8]) -> bool {
    let matched = line.starts_with(name.as_bytes());

    if matched {
        *line = &line[name.len()..];
    }

    matched
}

/// The `<mail>` of an `author-mail`/`committer-mail` line without the angle brackets.
#[inline]
fn blame_mail(mut line: &[u8]) -> &[u8] {
    if let Some(end) = strchr(line, b'>') {
        line = &line[..end];
    }
    if line.first() == Some(&b'<') {
        line = &line[1..];
    }
    line
}

/// C `parse_blame_info(commit, author, committer, line)`: `author`/`committer` are the
/// caller's scratch buffers (`char[SIZEOF_STR]`) that collect the ident between the
/// `author`/`author-mail`/`author-time`... lines.  Returns true on the `filename` line
/// (commit info complete).
pub fn parse_blame_info(commit: &mut BlameCommit, author: &mut BString, committer: &mut BString, line: &[u8]) -> bool {
    let mut line = cstr(line);

    if match_blame_header("author ", &mut line) {
        string_ncopy_do(author, SIZEOF_STR, line);
    } else if match_blame_header("author-mail ", &mut line) {
        commit.author = Some(get_author(author, blame_mail(line)));
        author.clear();
    } else if match_blame_header("author-time ", &mut line) {
        parse_timesec(&mut commit.author_time, line);
    } else if match_blame_header("author-tz ", &mut line) {
        parse_timezone(&mut commit.author_time, line);
    } else if match_blame_header("committer ", &mut line) {
        string_ncopy_do(committer, SIZEOF_STR, line);
    } else if match_blame_header("committer-mail ", &mut line) {
        commit.committer = Some(get_author(committer, blame_mail(line)));
        committer.clear();
    } else if match_blame_header("committer-time ", &mut line) {
        parse_timesec(&mut commit.commit_time, line);
    } else if match_blame_header("committer-tz ", &mut line) {
        parse_timezone(&mut commit.commit_time, line);
    } else if match_blame_header("summary ", &mut line) {
        /* char title[128] */
        string_ncopy(&mut commit.title, 128, line);
    } else if match_blame_header("previous ", &mut line) {
        if line.len() <= repo_sizeof_rev() {
            return false;
        }
        string_copy_rev(&mut commit.parent_id, line);
        line = &line[repo_sizeof_rev()..];
        commit.parent_filename = Some(get_path(line));
    } else if match_blame_header("filename ", &mut line) {
        commit.filename = Some(get_path(line));
        return true;
    }

    false
}

/*
 * Diff.
 */

/// C `parse_ulong(&pos, &value, skip, optional)`; `*pos` is an offset into `line`.
fn parse_ulong(line: &[u8], pos_ptr: &mut usize, value: &mut u64, skip: u8, optional: bool) -> bool {
    let mut start = *pos_ptr;

    if line.get(start).copied().unwrap_or(0) != skip {
        return optional;
    }

    start += 1;
    let (number, consumed) = strtoul(&line[start..]);
    *value = number;
    if consumed == 0 {
        return false;
    }

    let mut end = start + consumed;
    while end < line.len() && isspace(line[end]) {
        end += 1;
    }
    *pos_ptr = end;
    true
}

pub fn parse_chunk_header(header: &mut ChunkHeader, line: &[u8]) -> bool {
    let line = cstr(line);
    let mut pos;

    *header = ChunkHeader::default();
    header.new.lines = 1;
    header.old.lines = 1;

    if line.starts_with(b"@@ -") {
        pos = "@@ -".len() - 1;
    } else if line.starts_with(b"@@@") {
        /* (line = strstr(line, " @@@")) while (*line != '-') line--; */
        match bstr::ByteSlice::find(line, b" @@@").and_then(|end| bstr::ByteSlice::rfind_byte(&line[..end], b'-')) {
            Some(minus) => pos = minus,
            /* C keeps walking backwards out of the line here (undefined behaviour). */
            None => return false,
        }
    } else {
        return false;
    }

    parse_ulong(line, &mut pos, &mut header.old.position, b'-', false)
        && parse_ulong(line, &mut pos, &mut header.old.lines, b',', true)
        && parse_ulong(line, &mut pos, &mut header.new.position, b'+', false)
        && parse_ulong(line, &mut pos, &mut header.new.lines, b',', true)
}

pub fn parse_chunk_lineno(lineno: &mut u64, chunk: &[u8], marker: i32) -> bool {
    let mut chunk_header = ChunkHeader::default();

    *lineno = 0;

    if !parse_chunk_header(&mut chunk_header, chunk) {
        return false;
    }

    *lineno = if marker == b'-' as i32 { chunk_header.old.position } else { chunk_header.new.position };
    true
}

/*
 * Caches.
 *
 * C keeps both caches in a `string_map` (libiberty hashtab); nothing ever iterates over
 * them, so the port uses a leaner interner: entries are never freed, the strings live in
 * leaked chunks and the table stores the full hash next to each reference, so a lookup is
 * one hash computation plus (almost always) one string comparison.
 */

/// Bump allocator for strings that live for the rest of the program.
struct Arena {
    chunk: *mut u8,
    used: usize,
    size: usize,
}

impl Arena {
    const CHUNK_SIZE: usize = 32 * 1024;
    const FIRST_CHUNK_SIZE: usize = 1024;

    const fn new() -> Arena {
        Arena { chunk: std::ptr::null_mut(), used: 0, size: 0 }
    }

    fn alloc(&mut self, bytes: &[u8]) -> &'static [u8] {
        if bytes.is_empty() {
            return b"";
        }
        if self.size - self.used < bytes.len() {
            /* The rest of the old chunk is wasted; long strings get a chunk of their own
             * without disturbing the current one. */
            if bytes.len() > Arena::CHUNK_SIZE / 4 {
                return Box::leak(bytes.to_vec().into_boxed_slice());
            }
            /* Start small (a start-up or a tiny repository needs a few names) and double up
             * to the full chunk size. */
            let size = if self.size == 0 { Arena::FIRST_CHUNK_SIZE } else { (self.size * 2).min(Arena::CHUNK_SIZE) };
            let size = size.max(bytes.len());
            let chunk: &'static mut [u8] = Box::leak(vec![0u8; size].into_boxed_slice());
            self.chunk = chunk.as_mut_ptr();
            self.used = 0;
            self.size = chunk.len();
        }
        // SAFETY: [used, used + len) lies inside the leaked chunk and is handed out only once.
        let dst = unsafe { std::slice::from_raw_parts_mut(self.chunk.add(self.used), bytes.len()) };
        dst.copy_from_slice(bytes);
        self.used += bytes.len();
        dst
    }
}

/// Hash for the caches (not the hashtab one: nothing depends on the layout).
#[inline]
fn cache_hash(bytes: &[u8]) -> u64 {
    const K: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut hash = (bytes.len() as u64).wrapping_mul(K);
    let mut chunks = bytes.chunks_exact(8);

    for chunk in &mut chunks {
        let word = u64::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7]]);
        hash = (hash ^ word).wrapping_mul(K);
        hash ^= hash >> 29;
    }
    let rest = chunks.remainder();
    if !rest.is_empty() {
        let mut word = [0u8; 8];
        word[..rest.len()].copy_from_slice(rest);
        hash = (hash ^ u64::from_le_bytes(word)).wrapping_mul(K);
        hash ^= hash >> 29;
    }
    hash
}

/// Open addressing (linear probing) set of interned values, keyed by a byte string that
/// each value knows (`key_of`).
struct Cache<V: Copy + 'static> {
    /// `(hash, value)`; `None` = free.  The length is zero or a power of two.
    slots: Vec<Option<(u64, V)>>,
    entries: usize,
    key_of: fn(V) -> &'static [u8],
}

impl<V: Copy + 'static> Cache<V> {
    const fn new(key_of: fn(V) -> &'static [u8]) -> Cache<V> {
        Cache { slots: Vec::new(), entries: 0, key_of }
    }

    #[inline]
    fn get(&self, hash: u64, key: &[u8]) -> Option<V> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut index = (hash >> 32) as usize & mask;

        loop {
            match self.slots[index] {
                None => return None,
                Some((slot_hash, value)) => {
                    if slot_hash == hash && (self.key_of)(value) == key {
                        return Some(value);
                    }
                }
            }
            index = (index + 1) & mask;
        }
    }

    fn insert_slot(slots: &mut [Option<(u64, V)>], hash: u64, value: V) {
        let mask = slots.len() - 1;
        let mut index = (hash >> 32) as usize & mask;

        while slots[index].is_some() {
            index = (index + 1) & mask;
        }
        slots[index] = Some((hash, value));
    }

    /// Add a value that is known not to be in the cache.
    fn put(&mut self, hash: u64, value: V) {
        if (self.entries + 1) * 2 > self.slots.len() {
            let size = (self.slots.len() * 2).max(64);
            let mut slots = vec![None; size];

            for (slot_hash, slot_value) in self.slots.iter().flatten() {
                Cache::insert_slot(&mut slots, *slot_hash, *slot_value);
            }
            self.slots = slots;
        }
        Cache::insert_slot(&mut self.slots, hash, value);
        self.entries += 1;
    }
}

struct PathCache {
    cache: Cache<&'static [u8]>,
    /// The result of the previous call: consecutive lookups of the same path are the norm
    /// (grep results, blame commits).
    last: &'static [u8],
}

static CACHE_ARENA: Global<Arena> = Global::new(Arena::new());
static PATH_CACHE: Global<PathCache> = Global::new(PathCache { cache: Cache::new(|path| path), last: b"" });

/// C `get_path(path)`: the interned copy of `path` (lives for the rest of the program).
///
/// Small cache to reduce memory consumption. No entries are ever freed.
pub fn get_path(path: &[u8]) -> &'static [u8] {
    let path = cstr(path);
    let state = PATH_CACHE.get();

    if state.last == path {
        return state.last;
    }

    let hash = cache_hash(path);
    let entry = match state.cache.get(hash, path) {
        Some(entry) => entry,
        None => {
            let entry = CACHE_ARENA.get().alloc(path);

            state.cache.put(hash, entry);
            entry
        }
    };

    state.last = entry;
    entry
}

struct AuthorCache {
    cache: Cache<&'static Ident>,
    /// C `char key[SIZEOF_STR + SIZEOF_STR]`.
    key: BString,
    /// The two most recently returned idents.
    last: [Option<&'static Ident>; 2],
}

static AUTHOR_CACHE: Global<AuthorCache> = Global::new(AuthorCache { cache: Cache::new(|ident| ident.key), key: Vec::new(), last: [None, None] });

/// C `get_author(name, email)`: the interned ident.
///
/// Small author cache to reduce memory consumption. No entries are ever freed.
pub fn get_author(name: &[u8], email: &[u8]) -> &'static Ident {
    let name = cstr(name);
    let email = cstr(email);
    let state = AUTHOR_CACHE.get();

    /* The idents of a commit and of its neighbours are very often the same: the two
     * most recent results are checked before the key is built and hashed.  (An ident found
     * by a lookup is the one its key maps to, and equal parts make an equal key.) */
    if email.len() + name.len() < SIZEOF_STR + SIZEOF_STR {
        for (pos, last) in state.last.iter().enumerate() {
            if let Some(last) = *last {
                if last.email == email && last.name == name && last.key.len() == email.len() + name.len() {
                    if pos == 1 {
                        state.last.swap(0, 1);
                    }
                    return last;
                }
            }
        }
    }

    /* string_format(key, "%s%s", email, name) into char[2 * SIZEOF_STR]: the lookup key is
     * the concatenation, truncated to the buffer size. */
    let key = &mut state.key;
    key.clear();
    key.extend_from_slice(email);
    key.extend_from_slice(name);
    key.truncate(SIZEOF_STR + SIZEOF_STR - 1);

    let hash = cache_hash(key);
    if let Some(ident) = state.cache.get(hash, key) {
        state.last = [Some(ident), state.last[0]];
        return ident;
    }

    let arena = CACHE_ARENA.get();
    let ident: &'static Ident = if key.len() == email.len() + name.len() {
        /* The key is email + name: one copy serves all three strings. */
        let key = arena.alloc(key);
        let (email, name) = key.split_at(email.len());

        Box::leak(Box::new(Ident { key, name, email }))
    } else {
        Box::leak(Box::new(Ident { key: arena.alloc(key), name: arena.alloc(name), email: arena.alloc(email) }))
    };

    state.cache.put(hash, ident);
    state.last = [Some(ident), state.last[0]];
    ident
}

/// A 4-byte handle of an `Option<&'static Ident>` for compact rows ([`ident_ref`],
/// [`ident_deref`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct IdentRef(u32);

struct IdentTable {
    /// Handle - 1 -> ident.
    idents: Vec<&'static Ident>,
    /// Open addressing table of handles, keyed by the address of the ident; 0 = free.
    slots: Vec<u32>,
    /// The two most recently used handles.
    last: [(usize, u32); 2],
}

static IDENT_TABLE: Global<IdentTable> = Global::new(IdentTable { idents: Vec::new(), slots: Vec::new(), last: [(0, 0); 2] });

#[inline]
fn ident_slot(address: usize, mask: usize) -> usize {
    (address.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) & mask
}

/// The handle of `ident` (which may be any ident that lives forever, interned or not).
pub fn ident_ref(ident: Option<&'static Ident>) -> IdentRef {
    let Some(ident) = ident else {
        return IdentRef(0);
    };
    let address = ident as *const Ident as usize;
    let table = IDENT_TABLE.get();

    if table.last[0].0 == address {
        return IdentRef(table.last[0].1);
    }
    if table.last[1].0 == address {
        table.last.swap(0, 1);
        return IdentRef(table.last[0].1);
    }

    if (table.idents.len() + 1) * 2 > table.slots.len() {
        let size = (table.slots.len() * 2).max(64);
        let mut slots = vec![0u32; size];

        for (index, ident) in table.idents.iter().enumerate() {
            let mut slot = ident_slot(*ident as *const Ident as usize, size - 1);

            while slots[slot] != 0 {
                slot = (slot + 1) & (size - 1);
            }
            slots[slot] = index as u32 + 1;
        }
        table.slots = slots;
    }

    let mask = table.slots.len() - 1;
    let mut slot = ident_slot(address, mask);
    let handle = loop {
        let handle = table.slots[slot];

        if handle == 0 {
            table.idents.push(ident);
            let handle = table.idents.len() as u32;
            table.slots[slot] = handle;
            break handle;
        }
        if std::ptr::eq(table.idents[handle as usize - 1], ident) {
            break handle;
        }
        slot = (slot + 1) & mask;
    };

    table.last = [(address, handle), table.last[0]];
    IdentRef(handle)
}

/// The ident of a handle made by [`ident_ref`].
#[inline]
pub fn ident_deref(ident: IdentRef) -> Option<&'static Ident> {
    if ident.0 == 0 {
        None
    } else {
        Some(IDENT_TABLE.get().idents[ident.0 as usize - 1])
    }
}

/// Number of leading `@` characters.
#[inline]
pub fn chunk_header_marker_length(data: &[u8]) -> u32 {
    data.iter().take_while(|&&c| c == b'@').count() as u32
}
