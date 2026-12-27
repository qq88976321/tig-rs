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

//! line.c / line.h — line types, line rules and colors.
//!
//! `enum line_type` is the `u16` newtype [`LineType`]: the built-in types are associated
//! constants (`LineType::DIFF_ADD`, also `LINE_DIFF_ADD`), custom types created by `color`
//! commands are appended at run time and get the next free numbers (starting at the value of
//! `LINE_NONE`, exactly like the C `line_rule[]` index does).

use crate::curses;
use crate::refdb::Ref;
use crate::string::{cstr, getenv, strncasecmp, BString};
use crate::tig::COLOR_DEFAULT;
use crate::types::{enum_equals, ReferenceType};
use crate::util::{detach, Global};

/// `enum line_type`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(transparent)]
pub struct LineType(pub u16);

impl LineType {
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
    #[inline]
    pub const fn from_index(index: usize) -> LineType {
        LineType(index as u16)
    }
}

impl LineType {
    pub const DIFF_HEADER: LineType = LineType(0);
    pub const DIFF_DEL_FILE: LineType = LineType(1);
    pub const DIFF_ADD_FILE: LineType = LineType(2);
    pub const DIFF_START: LineType = LineType(3);
    pub const DIFF_CHUNK: LineType = LineType(4);
    pub const DIFF_ADD: LineType = LineType(5);
    pub const DIFF_ADD2: LineType = LineType(6);
    pub const DIFF_DEL: LineType = LineType(7);
    pub const DIFF_DEL2: LineType = LineType(8);
    pub const DIFF_INDEX: LineType = LineType(9);
    pub const DIFF_OLDMODE: LineType = LineType(10);
    pub const DIFF_NEWMODE: LineType = LineType(11);
    pub const DIFF_NEWFMODE: LineType = LineType(12);
    pub const DIFF_DELFMODE: LineType = LineType(13);
    pub const DIFF_RENAME_FROM: LineType = LineType(14);
    pub const DIFF_RENAME_TO: LineType = LineType(15);
    pub const DIFF_SIMILARITY: LineType = LineType(16);
    pub const DIFF_NO_NEWLINE: LineType = LineType(17);
    pub const DIFF_ADD_HIGHLIGHT: LineType = LineType(18);
    pub const DIFF_DEL_HIGHLIGHT: LineType = LineType(19);
    pub const PP_MERGE: LineType = LineType(20);
    pub const PP_REFS: LineType = LineType(21);
    pub const PP_REFLOG: LineType = LineType(22);
    pub const PP_REFLOGMSG: LineType = LineType(23);
    pub const COMMIT: LineType = LineType(24);
    pub const PARENT: LineType = LineType(25);
    pub const TREE: LineType = LineType(26);
    pub const AUTHOR: LineType = LineType(27);
    pub const COMMITTER: LineType = LineType(28);
    pub const DEFAULT: LineType = LineType(29);
    pub const CURSOR: LineType = LineType(30);
    pub const CURSOR_BLUR: LineType = LineType(31);
    pub const STATUS: LineType = LineType(32);
    pub const DELIMITER: LineType = LineType(33);
    pub const DATE: LineType = LineType(34);
    pub const MODE: LineType = LineType(35);
    pub const ID: LineType = LineType(36);
    pub const OVERFLOW: LineType = LineType(37);
    pub const DIRECTORY: LineType = LineType(38);
    pub const FILE: LineType = LineType(39);
    pub const FILE_SIZE: LineType = LineType(40);
    pub const LINE_NUMBER: LineType = LineType(41);
    pub const TITLE_BLUR: LineType = LineType(42);
    pub const TITLE_FOCUS: LineType = LineType(43);
    pub const HEADER: LineType = LineType(44);
    pub const SECTION: LineType = LineType(45);
    pub const MAIN_COMMIT: LineType = LineType(46);
    pub const MAIN_ANNOTATED: LineType = LineType(47);
    pub const MAIN_TAG: LineType = LineType(48);
    pub const MAIN_LOCAL_TAG: LineType = LineType(49);
    pub const MAIN_REMOTE: LineType = LineType(50);
    pub const MAIN_STASH: LineType = LineType(51);
    pub const MAIN_NOTE: LineType = LineType(52);
    pub const MAIN_PREFETCH: LineType = LineType(53);
    pub const MAIN_OTHER: LineType = LineType(54);
    pub const MAIN_REPLACE: LineType = LineType(55);
    pub const MAIN_TRACKED: LineType = LineType(56);
    pub const MAIN_REF: LineType = LineType(57);
    pub const MAIN_HEAD: LineType = LineType(58);
    pub const STAT_NONE: LineType = LineType(59);
    pub const STAT_STAGED: LineType = LineType(60);
    pub const STAT_UNSTAGED: LineType = LineType(61);
    pub const STAT_UNTRACKED: LineType = LineType(62);
    pub const HELP_GROUP: LineType = LineType(63);
    pub const HELP_ACTION: LineType = LineType(64);
    pub const HELP_TOGGLE: LineType = LineType(65);
    pub const DIFF_STAT: LineType = LineType(66);
    pub const PALETTE_0: LineType = LineType(67);
    pub const PALETTE_1: LineType = LineType(68);
    pub const PALETTE_2: LineType = LineType(69);
    pub const PALETTE_3: LineType = LineType(70);
    pub const PALETTE_4: LineType = LineType(71);
    pub const PALETTE_5: LineType = LineType(72);
    pub const PALETTE_6: LineType = LineType(73);
    pub const PALETTE_7: LineType = LineType(74);
    pub const PALETTE_8: LineType = LineType(75);
    pub const PALETTE_9: LineType = LineType(76);
    pub const PALETTE_10: LineType = LineType(77);
    pub const PALETTE_11: LineType = LineType(78);
    pub const PALETTE_12: LineType = LineType(79);
    pub const PALETTE_13: LineType = LineType(80);
    pub const GRAPH_COMMIT: LineType = LineType(81);
    pub const SEARCH_RESULT: LineType = LineType(82);
    /* Not in upstream: see `syntax_token_type()`. */
    pub const SYNTAX_KEYWORD: LineType = LineType(83);
    pub const SYNTAX_TYPE: LineType = LineType(84);
    pub const SYNTAX_STRING: LineType = LineType(85);
    pub const SYNTAX_NUMBER: LineType = LineType(86);
    pub const SYNTAX_COMMENT: LineType = LineType(87);
    pub const SYNTAX_ADD: LineType = LineType(88);
    pub const SYNTAX_DEL: LineType = LineType(89);
    pub const SYNTAX_ADD_HIGHLIGHT: LineType = LineType(90);
    pub const SYNTAX_DEL_HIGHLIGHT: LineType = LineType(91);
    /// `LINE_NONE`: one past the built-in types (custom line rules are numbered from here on!).
    pub const NONE: LineType = LineType(92);
}

pub const LINE_DIFF_HEADER: LineType = LineType::DIFF_HEADER;
pub const LINE_DIFF_DEL_FILE: LineType = LineType::DIFF_DEL_FILE;
pub const LINE_DIFF_ADD_FILE: LineType = LineType::DIFF_ADD_FILE;
pub const LINE_DIFF_START: LineType = LineType::DIFF_START;
pub const LINE_DIFF_CHUNK: LineType = LineType::DIFF_CHUNK;
pub const LINE_DIFF_ADD: LineType = LineType::DIFF_ADD;
pub const LINE_DIFF_ADD2: LineType = LineType::DIFF_ADD2;
pub const LINE_DIFF_DEL: LineType = LineType::DIFF_DEL;
pub const LINE_DIFF_DEL2: LineType = LineType::DIFF_DEL2;
pub const LINE_DIFF_INDEX: LineType = LineType::DIFF_INDEX;
pub const LINE_DIFF_OLDMODE: LineType = LineType::DIFF_OLDMODE;
pub const LINE_DIFF_NEWMODE: LineType = LineType::DIFF_NEWMODE;
pub const LINE_DIFF_NEWFMODE: LineType = LineType::DIFF_NEWFMODE;
pub const LINE_DIFF_DELFMODE: LineType = LineType::DIFF_DELFMODE;
pub const LINE_DIFF_RENAME_FROM: LineType = LineType::DIFF_RENAME_FROM;
pub const LINE_DIFF_RENAME_TO: LineType = LineType::DIFF_RENAME_TO;
pub const LINE_DIFF_SIMILARITY: LineType = LineType::DIFF_SIMILARITY;
pub const LINE_DIFF_NO_NEWLINE: LineType = LineType::DIFF_NO_NEWLINE;
pub const LINE_DIFF_ADD_HIGHLIGHT: LineType = LineType::DIFF_ADD_HIGHLIGHT;
pub const LINE_DIFF_DEL_HIGHLIGHT: LineType = LineType::DIFF_DEL_HIGHLIGHT;
pub const LINE_PP_MERGE: LineType = LineType::PP_MERGE;
pub const LINE_PP_REFS: LineType = LineType::PP_REFS;
pub const LINE_PP_REFLOG: LineType = LineType::PP_REFLOG;
pub const LINE_PP_REFLOGMSG: LineType = LineType::PP_REFLOGMSG;
pub const LINE_COMMIT: LineType = LineType::COMMIT;
pub const LINE_PARENT: LineType = LineType::PARENT;
pub const LINE_TREE: LineType = LineType::TREE;
pub const LINE_AUTHOR: LineType = LineType::AUTHOR;
pub const LINE_COMMITTER: LineType = LineType::COMMITTER;
pub const LINE_DEFAULT: LineType = LineType::DEFAULT;
pub const LINE_CURSOR: LineType = LineType::CURSOR;
pub const LINE_CURSOR_BLUR: LineType = LineType::CURSOR_BLUR;
pub const LINE_STATUS: LineType = LineType::STATUS;
pub const LINE_DELIMITER: LineType = LineType::DELIMITER;
pub const LINE_DATE: LineType = LineType::DATE;
pub const LINE_MODE: LineType = LineType::MODE;
pub const LINE_ID: LineType = LineType::ID;
pub const LINE_OVERFLOW: LineType = LineType::OVERFLOW;
pub const LINE_DIRECTORY: LineType = LineType::DIRECTORY;
pub const LINE_FILE: LineType = LineType::FILE;
pub const LINE_FILE_SIZE: LineType = LineType::FILE_SIZE;
pub const LINE_LINE_NUMBER: LineType = LineType::LINE_NUMBER;
pub const LINE_TITLE_BLUR: LineType = LineType::TITLE_BLUR;
pub const LINE_TITLE_FOCUS: LineType = LineType::TITLE_FOCUS;
pub const LINE_HEADER: LineType = LineType::HEADER;
pub const LINE_SECTION: LineType = LineType::SECTION;
pub const LINE_MAIN_COMMIT: LineType = LineType::MAIN_COMMIT;
pub const LINE_MAIN_ANNOTATED: LineType = LineType::MAIN_ANNOTATED;
pub const LINE_MAIN_TAG: LineType = LineType::MAIN_TAG;
pub const LINE_MAIN_LOCAL_TAG: LineType = LineType::MAIN_LOCAL_TAG;
pub const LINE_MAIN_REMOTE: LineType = LineType::MAIN_REMOTE;
pub const LINE_MAIN_STASH: LineType = LineType::MAIN_STASH;
pub const LINE_MAIN_NOTE: LineType = LineType::MAIN_NOTE;
pub const LINE_MAIN_PREFETCH: LineType = LineType::MAIN_PREFETCH;
pub const LINE_MAIN_OTHER: LineType = LineType::MAIN_OTHER;
pub const LINE_MAIN_REPLACE: LineType = LineType::MAIN_REPLACE;
pub const LINE_MAIN_TRACKED: LineType = LineType::MAIN_TRACKED;
pub const LINE_MAIN_REF: LineType = LineType::MAIN_REF;
pub const LINE_MAIN_HEAD: LineType = LineType::MAIN_HEAD;
pub const LINE_STAT_NONE: LineType = LineType::STAT_NONE;
pub const LINE_STAT_STAGED: LineType = LineType::STAT_STAGED;
pub const LINE_STAT_UNSTAGED: LineType = LineType::STAT_UNSTAGED;
pub const LINE_STAT_UNTRACKED: LineType = LineType::STAT_UNTRACKED;
pub const LINE_HELP_GROUP: LineType = LineType::HELP_GROUP;
pub const LINE_HELP_ACTION: LineType = LineType::HELP_ACTION;
pub const LINE_HELP_TOGGLE: LineType = LineType::HELP_TOGGLE;
pub const LINE_DIFF_STAT: LineType = LineType::DIFF_STAT;
pub const LINE_PALETTE_0: LineType = LineType::PALETTE_0;
pub const LINE_PALETTE_1: LineType = LineType::PALETTE_1;
pub const LINE_PALETTE_2: LineType = LineType::PALETTE_2;
pub const LINE_PALETTE_3: LineType = LineType::PALETTE_3;
pub const LINE_PALETTE_4: LineType = LineType::PALETTE_4;
pub const LINE_PALETTE_5: LineType = LineType::PALETTE_5;
pub const LINE_PALETTE_6: LineType = LineType::PALETTE_6;
pub const LINE_PALETTE_7: LineType = LineType::PALETTE_7;
pub const LINE_PALETTE_8: LineType = LineType::PALETTE_8;
pub const LINE_PALETTE_9: LineType = LineType::PALETTE_9;
pub const LINE_PALETTE_10: LineType = LineType::PALETTE_10;
pub const LINE_PALETTE_11: LineType = LineType::PALETTE_11;
pub const LINE_PALETTE_12: LineType = LineType::PALETTE_12;
pub const LINE_PALETTE_13: LineType = LineType::PALETTE_13;
pub const LINE_GRAPH_COMMIT: LineType = LineType::GRAPH_COMMIT;
pub const LINE_SEARCH_RESULT: LineType = LineType::SEARCH_RESULT;
pub const LINE_SYNTAX_KEYWORD: LineType = LineType::SYNTAX_KEYWORD;
pub const LINE_SYNTAX_TYPE: LineType = LineType::SYNTAX_TYPE;
pub const LINE_SYNTAX_STRING: LineType = LineType::SYNTAX_STRING;
pub const LINE_SYNTAX_NUMBER: LineType = LineType::SYNTAX_NUMBER;
pub const LINE_SYNTAX_COMMENT: LineType = LineType::SYNTAX_COMMENT;
pub const LINE_SYNTAX_ADD: LineType = LineType::SYNTAX_ADD;
pub const LINE_SYNTAX_DEL: LineType = LineType::SYNTAX_DEL;
pub const LINE_SYNTAX_ADD_HIGHLIGHT: LineType = LineType::SYNTAX_ADD_HIGHLIGHT;
pub const LINE_SYNTAX_DEL_HIGHLIGHT: LineType = LineType::SYNTAX_DEL_HIGHLIGHT;
pub const LINE_NONE: LineType = LineType::NONE;

/// `LINE_INFO`: `(name, line prefix)` of the built-in line types, in `enum line_type` order.
pub static LINE_INFO: [(&str, &[u8]); 92] = [
    ("DIFF_HEADER", b"diff --"),
    ("DIFF_DEL_FILE", b"--- "),
    ("DIFF_ADD_FILE", b"+++ "),
    ("DIFF_START", b"---"),
    ("DIFF_CHUNK", b"@@"),
    ("DIFF_ADD", b"+"),
    ("DIFF_ADD2", b" +"),
    ("DIFF_DEL", b"-"),
    ("DIFF_DEL2", b" -"),
    ("DIFF_INDEX", b"index "),
    ("DIFF_OLDMODE", b"old mode "),
    ("DIFF_NEWMODE", b"new mode "),
    ("DIFF_NEWFMODE", b"new file mode "),
    ("DIFF_DELFMODE", b"deleted file mode "),
    ("DIFF_RENAME_FROM", b"rename from "),
    ("DIFF_RENAME_TO", b"rename to "),
    ("DIFF_SIMILARITY", b"similarity "),
    ("DIFF_NO_NEWLINE", b"\\ No newline at end of file"),
    ("DIFF_ADD_HIGHLIGHT", b""),
    ("DIFF_DEL_HIGHLIGHT", b""),
    ("PP_MERGE", b"Merge: "),
    ("PP_REFS", b"Refs: "),
    ("PP_REFLOG", b"Reflog: "),
    ("PP_REFLOGMSG", b"Reflog message: "),
    ("COMMIT", b"commit "),
    ("PARENT", b"parent "),
    ("TREE", b"tree "),
    ("AUTHOR", b"author "),
    ("COMMITTER", b"committer "),
    ("DEFAULT", b""),
    ("CURSOR", b""),
    ("CURSOR_BLUR", b""),
    ("STATUS", b""),
    ("DELIMITER", b""),
    ("DATE", b""),
    ("MODE", b""),
    ("ID", b""),
    ("OVERFLOW", b""),
    ("DIRECTORY", b""),
    ("FILE", b""),
    ("FILE_SIZE", b""),
    ("LINE_NUMBER", b""),
    ("TITLE_BLUR", b""),
    ("TITLE_FOCUS", b""),
    ("HEADER", b""),
    ("SECTION", b""),
    ("MAIN_COMMIT", b""),
    ("MAIN_ANNOTATED", b""),
    ("MAIN_TAG", b""),
    ("MAIN_LOCAL_TAG", b""),
    ("MAIN_REMOTE", b""),
    ("MAIN_STASH", b""),
    ("MAIN_NOTE", b""),
    ("MAIN_PREFETCH", b""),
    ("MAIN_OTHER", b""),
    ("MAIN_REPLACE", b""),
    ("MAIN_TRACKED", b""),
    ("MAIN_REF", b""),
    ("MAIN_HEAD", b""),
    ("STAT_NONE", b""),
    ("STAT_STAGED", b""),
    ("STAT_UNSTAGED", b""),
    ("STAT_UNTRACKED", b""),
    ("HELP_GROUP", b""),
    ("HELP_ACTION", b""),
    ("HELP_TOGGLE", b""),
    ("DIFF_STAT", b""),
    ("PALETTE_0", b""),
    ("PALETTE_1", b""),
    ("PALETTE_2", b""),
    ("PALETTE_3", b""),
    ("PALETTE_4", b""),
    ("PALETTE_5", b""),
    ("PALETTE_6", b""),
    ("PALETTE_7", b""),
    ("PALETTE_8", b""),
    ("PALETTE_9", b""),
    ("PALETTE_10", b""),
    ("PALETTE_11", b""),
    ("PALETTE_12", b""),
    ("PALETTE_13", b""),
    ("GRAPH_COMMIT", b""),
    ("SEARCH_RESULT", b""),
    ("SYNTAX_KEYWORD", b""),
    ("SYNTAX_TYPE", b""),
    ("SYNTAX_STRING", b""),
    ("SYNTAX_NUMBER", b""),
    ("SYNTAX_COMMENT", b""),
    ("SYNTAX_ADD", b""),
    ("SYNTAX_DEL", b""),
    ("SYNTAX_ADD_HIGHLIGHT", b""),
    ("SYNTAX_DEL_HIGHLIGHT", b""),
];

/// The colors of the `SYNTAX_*` line types for a dark background.  They are not in the tigrc,
/// because that of an older tig package can replace the built-in one.
static SYNTAX_COLORS: [(LineType, i32, i32); 9] = [
    (LINE_SYNTAX_KEYWORD, 81, COLOR_DEFAULT),
    (LINE_SYNTAX_TYPE, 222, COLOR_DEFAULT),
    (LINE_SYNTAX_STRING, 186, COLOR_DEFAULT),
    (LINE_SYNTAX_NUMBER, 183, COLOR_DEFAULT),
    (LINE_SYNTAX_COMMENT, 248, COLOR_DEFAULT),
    (LINE_SYNTAX_ADD, COLOR_DEFAULT, 22),
    (LINE_SYNTAX_DEL, COLOR_DEFAULT, 52),
    (LINE_SYNTAX_ADD_HIGHLIGHT, COLOR_DEFAULT, 28),
    (LINE_SYNTAX_DEL_HIGHLIGHT, COLOR_DEFAULT, 88),
];

const SYNTAX_TOKENS: u16 = LINE_SYNTAX_ADD.0 - LINE_SYNTAX_KEYWORD.0;
const SYNTAX_LINES: u16 = LINE_NONE.0 - LINE_SYNTAX_ADD.0;
/// Line types from here on are combinations of a token and a changed line, not rules.
const SYNTAX_COMBINATION_BASE: u16 = u16::MAX - SYNTAX_TOKENS * SYNTAX_LINES;

/// The colors of the combinations, set by `init_colors()`.
static SYNTAX_COMBINATION: Global<Vec<LineInfo>> = Global::new(Vec::new());

/// The type for a `token` (`LINE_SYNTAX_KEYWORD` etc.) in a line of type `line`: it has the
/// text color of the token on the background of the line, if that is a changed one
/// (`LINE_SYNTAX_ADD` etc.).
pub const fn syntax_token_type(token: LineType, line: LineType) -> LineType {
    if line.0 < LINE_SYNTAX_ADD.0 || line.0 >= LINE_NONE.0 {
        return token;
    }
    LineType(SYNTAX_COMBINATION_BASE + (line.0 - LINE_SYNTAX_ADD.0) * SYNTAX_TOKENS + (token.0 - LINE_SYNTAX_KEYWORD.0))
}

/// Whether the terminal has the colors for syntax highlighting.
pub fn has_syntax_colors() -> bool {
    !SYNTAX_COMBINATION.get().is_empty()
}

/// `struct line_info`: colors of a line type, per keymap/view prefix (linked list hanging
/// off the rule; the first element is embedded in the rule and is the unprefixed default).
#[derive(Debug)]
pub struct LineInfo {
    /// List of line info matching this line type.
    pub next: Option<Box<LineInfo>>,
    /// View (or keymap) name; `None` for the default.  All prefixes are keymap names, so
    /// comparing the strings is equivalent to C's pointer comparison.
    pub prefix: Option<&'static str>,
    /// Color and text attributes for the lines.
    pub fg: i32,
    pub bg: i32,
    pub attr: i32,
    pub color_pair: i32,
}

impl LineInfo {
    pub const fn new(prefix: Option<&'static str>) -> LineInfo {
        LineInfo { next: None, prefix, fg: COLOR_DEFAULT, bg: COLOR_DEFAULT, attr: 0, color_pair: 0 }
    }
}

/// `struct line_rule`.  Also used as the *query* passed to [`add_line_rule`]
/// (then only `name` or `line`/`regex` are filled in).
pub struct LineRule {
    /// Option name (`namelen` is `name.len()`); built-in rules use the `LINE_INFO` names
    /// (`"DIFF_HEADER"`), custom rules have an empty name.
    pub name: BString,
    /// Queries only: C `query->name != NULL`, i.e. the query looks a rule up by name (an
    /// unquoted `color` area, possibly the empty string) rather than by line prefix.  A named
    /// query never creates a rule.
    pub by_name: bool,
    /// The start of line to match (`linelen` is `line.len()`).
    pub line: BString,
    /// Pre-compiled regexp (`regcomp`), owned by the rule.
    pub regex: Option<Box<libc::regex_t>>,
    /// List of line info matching this rule.
    pub info: LineInfo,
}

impl LineRule {
    /// An empty query (C: `struct line_rule rule = {0}`).
    pub fn query() -> LineRule {
        LineRule { name: Vec::new(), by_name: false, line: Vec::new(), regex: None, info: LineInfo::new(None) }
    }
}

impl Drop for LineRule {
    /// C: `regfree(query->regex); free(query->regex);` (and `free(query->line)`).
    fn drop(&mut self) {
        if let Some(regex) = self.regex.as_mut() {
            unsafe { libc::regfree(&mut **regex) };
        }
    }
}

/// `static struct line_rule *line_rule` + `line_rules`.
static LINE_RULE: Global<Vec<LineRule>> = Global::new(Vec::new());

/// `static struct line_info **color_pair` + `color_pairs`.  C stores pointers to the line
/// infos (whose colors may change later); here an info is identified by its rule index and
/// its position in the rule's info list, which stays valid when the rule table grows.
static COLOR_PAIR: Global<Vec<(u32, u32)>> = Global::new(Vec::new());

/*
 * Line type lookup.
 *
 * `get_line_type()` is called for every line of pager/diff output.  C walks all rules for
 * every line; the result only depends on the first rule (in table order) that matches, and a
 * prefix rule can only match lines starting with its first byte (either case).  So the rules
 * are indexed by first byte and only the handful of candidates for a line are compared, in
 * table order.  Rules with a regex (custom `color "/.../"` rules) are kept in a separate
 * ordered list and merged into the walk, so the outcome is identical to the C loop.
 */

/// A prefix rule candidate: rule index and the rule's line prefix inside `LineMatcher::text`.
#[derive(Clone, Copy)]
struct LineCandidate {
    rule: u16,
    len: u16,
    start: u32,
    /// The first (up to) eight bytes of the lower-cased prefix as a little endian word, and
    /// the mask of the bytes that are part of it.
    key: u64,
    mask: u64,
}

/// ASCII-lower-case the eight bytes of `word`.
#[inline(always)]
fn lower8(word: u64) -> u64 {
    let heptets = word & 0x7f7f_7f7f_7f7f_7f7f;
    let ge_a = heptets + 0x3f3f_3f3f_3f3f_3f3f; /* bit 7: >= 'A' */
    let gt_z = heptets + 0x2525_2525_2525_2525; /* bit 7: > 'Z' */
    let upper = ge_a & !gt_z & !word & 0x8080_8080_8080_8080;

    word | (upper >> 2)
}

/// The first eight bytes of `line` (zero padded) as a little endian word.
#[inline(always)]
fn head8(line: &[u8]) -> u64 {
    if line.len() >= 8 {
        u64::from_le_bytes([line[0], line[1], line[2], line[3], line[4], line[5], line[6], line[7]])
    } else {
        let mut bytes = [0u8; 8];

        bytes[..line.len()].copy_from_slice(line);
        u64::from_le_bytes(bytes)
    }
}

struct LineMatcher {
    /// Per first byte of a line: `(start, count)` of its candidates in `cand`.
    first: [(u16, u16); 256],
    /// Candidates grouped by first byte, in rule order inside a group.
    cand: Vec<LineCandidate>,
    /// The rule prefixes (lower-cased) referenced by `cand`.
    text: Vec<u8>,
    /// Indexes of the rules with a regex, ascending.
    regex: Vec<u16>,
    /// NUL-terminated copy of the line for `regexec()`.
    scratch: Vec<u8>,
    /// The rule table changed since the index was built.  It is rebuilt by the next
    /// [`get_line_type`], not per added rule: a start-up adds ~70 `color` rules and may
    /// never classify a line.
    stale: bool,
}

static LINE_MATCHER: Global<LineMatcher> =
    Global::new(LineMatcher { first: [(0, 0); 256], cand: Vec::new(), text: Vec::new(), regex: Vec::new(), scratch: Vec::new(), stale: false });

/// The rule table changed: the lookup index has to be rebuilt before its next use.
#[inline]
fn update_line_matcher() {
    LINE_MATCHER.get().stale = true;
}

/// Rebuild the lookup index after the rule table changed.
#[cold]
#[inline(never)]
fn rebuild_line_matcher() {
    let rules = LINE_RULE.get();
    let matcher = LINE_MATCHER.get();
    let mut count = [0u16; 256];

    matcher.stale = false;

    matcher.cand.clear();
    matcher.text.clear();
    matcher.regex.clear();

    for (index, rule) in rules.iter().enumerate() {
        if rule.regex.is_some() {
            matcher.regex.push(index as u16);
        }
        if let Some(&c) = rule.line.first() {
            count[c.to_ascii_lowercase() as usize] += 1;
            if c.to_ascii_lowercase() != c.to_ascii_uppercase() {
                count[c.to_ascii_uppercase() as usize] += 1;
            }
        }
    }

    let mut start = 0u16;
    for c in 0..256 {
        matcher.first[c] = (start, 0);
        start += count[c];
    }
    matcher.cand.resize(start as usize, LineCandidate { rule: 0, len: 0, start: 0, key: 0, mask: 0 });

    for (index, rule) in rules.iter().enumerate() {
        let Some(&c) = rule.line.first() else { continue };
        let mut candidate = LineCandidate { rule: index as u16, len: rule.line.len() as u16, start: matcher.text.len() as u32, key: 0, mask: 0 };

        matcher.text.extend(rule.line.iter().map(|c| c.to_ascii_lowercase()));
        let keylen = rule.line.len().min(8);
        candidate.key = head8(&matcher.text[candidate.start as usize..candidate.start as usize + keylen]);
        candidate.mask = if keylen == 8 { u64::MAX } else { (1u64 << (8 * keylen)) - 1 };
        /* A prefix with a NUL in its first bytes cannot be told from a short line by the
         * zero padded word: such a candidate is always compared in full. */
        if rule.line[..keylen].contains(&0) {
            candidate.key = 0;
            candidate.mask = 0;
        }
        for c in [c.to_ascii_lowercase(), c.to_ascii_uppercase()] {
            let (start, used) = &mut matcher.first[c as usize];
            matcher.cand[(*start + *used) as usize] = candidate;
            *used += 1;
            if c.to_ascii_lowercase() == c.to_ascii_uppercase() {
                break;
            }
        }
    }
}

/// `linelen >= rule->linelen && !strncasecmp(rule->line, line, rule->linelen)` with the
/// rule's prefix already lower-cased.  (A NUL inside the compared part of `line` can never
/// equal a prefix byte, which gives the same result as C's `strlen()` based length check.)
#[inline(always)]
fn line_has_prefix(line: &[u8], prefix: &[u8]) -> bool {
    line.len() >= prefix.len() && line.iter().zip(prefix).all(|(&c, &p)| c.to_ascii_lowercase() == p)
}

/// C `get_line_type(line)`: classify a line of pager/diff output.
#[inline]
pub fn get_line_type(line: &[u8]) -> LineType {
    if LINE_MATCHER.get().stale {
        rebuild_line_matcher();
    }
    let matcher = LINE_MATCHER.get();
    let candidates = match line.first() {
        Some(&c) => {
            let (start, count) = matcher.first[c as usize];
            start as usize..start as usize + count as usize
        }
        None => 0..0,
    };

    if !matcher.regex.is_empty() {
        return get_line_type_regex(matcher, line, candidates);
    }
    let candidates = &matcher.cand[candidates];

    if candidates.is_empty() {
        return LINE_DEFAULT;
    }

    /* The first eight bytes of the line and of each prefix are compared as one word; only
     * a prefix that agrees there (and is longer, or has no usable word) is compared in full. */
    let head = lower8(head8(line));

    for candidate in candidates {
        if head & candidate.mask != candidate.key {
            continue;
        }
        /* Case insensitive search matches Signed-off-by lines better. */
        let start = candidate.start as usize;
        if (candidate.mask != 0 && candidate.len <= 8) || line_has_prefix(line, &matcher.text[start..start + candidate.len as usize]) {
            return LineType(candidate.rule);
        }
    }

    LINE_DEFAULT
}

/// The general form of [`get_line_type`] used when regex rules exist: walk the prefix
/// candidates and the regex rules together in rule order.
#[inline(never)]
fn get_line_type_regex(matcher: &mut LineMatcher, line: &[u8], candidates: std::ops::Range<usize>) -> LineType {
    let rules = LINE_RULE.get();
    let mut candidate_pos = 0;
    let mut regex_pos = 0;

    let line = cstr(line);
    let mut scratch = std::mem::take(&mut matcher.scratch);
    scratch.clear();
    scratch.extend_from_slice(line);
    scratch.push(0);

    let candidates = &matcher.cand[candidates];
    let mut result = LINE_DEFAULT;
    loop {
        let candidate = candidates.get(candidate_pos);
        let regex = matcher.regex.get(regex_pos).copied();
        let type_ = match (candidate, regex) {
            (Some(candidate), Some(regex)) => candidate.rule.min(regex),
            (Some(candidate), None) => candidate.rule,
            (None, Some(regex)) => regex,
            (None, None) => break,
        };

        if regex == Some(type_) {
            regex_pos += 1;
            if let Some(regex) = rules[type_ as usize].regex.as_deref() {
                let matched =
                    unsafe { libc::regexec(regex, scratch.as_ptr() as *const libc::c_char, 0, std::ptr::null_mut(), 0) } == 0;
                if matched {
                    result = LineType(type_);
                    break;
                }
            }
        }

        if let Some(candidate) = candidate {
            if candidate.rule == type_ {
                let start = candidate.start as usize;
                candidate_pos += 1;
                if line_has_prefix(line, &matcher.text[start..start + candidate.len as usize]) {
                    result = LineType(type_);
                    break;
                }
            }
        }
    }

    matcher.scratch = scratch;
    result
}

pub fn get_line_type_from_ref(ref_: &Ref) -> LineType {
    match ref_.type_ {
        ReferenceType::HEAD => LINE_MAIN_HEAD,
        ReferenceType::LOCAL_TAG => LINE_MAIN_LOCAL_TAG,
        ReferenceType::TAG => LINE_MAIN_TAG,
        ReferenceType::TRACKED_REMOTE => LINE_MAIN_TRACKED,
        ReferenceType::REMOTE => LINE_MAIN_REMOTE,
        ReferenceType::STASH => LINE_MAIN_STASH,
        ReferenceType::NOTE => LINE_MAIN_NOTE,
        ReferenceType::PREFETCH => LINE_MAIN_PREFETCH,
        ReferenceType::OTHER => LINE_MAIN_OTHER,
        ReferenceType::REPLACE => LINE_MAIN_REPLACE,
        _ => LINE_MAIN_REF,
    }
}

/// C `get_line_type_name(type)`: the rule's name (`"DIFF_HEADER"`, `""` for custom rules).
pub fn get_line_type_name(type_: LineType) -> &'static [u8] {
    let rules = LINE_RULE.get();
    assert!(type_.index() < rules.len());
    detach(&rules[type_.index()].name[..])
}

/// C `info->prefix == prefix` for two non-NULL prefixes.  All prefixes are keymap names
/// (unique statics), so comparing the text is equivalent to comparing the pointers.
#[inline(always)]
fn same_prefix(a: Option<&'static str>, b: Option<&'static str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => std::ptr::eq(a, b) || a == b,
        (None, None) => true,
        _ => false,
    }
}

/// C `get_line_info(prefix, type)`: the info for `prefix` or the rule's default info.
#[inline]
pub fn get_line_info(prefix: Option<&'static str>, type_: LineType) -> &'static mut LineInfo {
    if type_.0 >= SYNTAX_COMBINATION_BASE {
        return &mut SYNTAX_COMBINATION.get()[(type_.0 - SYNTAX_COMBINATION_BASE) as usize];
    }

    let rules = LINE_RULE.get();
    assert!(type_.index() < rules.len());
    let rule: *mut LineInfo = &mut rules[type_.index()].info;

    unsafe {
        /* Without view specific colors every lookup ends at the rule's own info. */
        if (*rule).next.is_none() {
            return &mut *rule;
        }

        let mut info = rule;
        loop {
            if same_prefix((*info).prefix, prefix) {
                return &mut *info;
            }
            match (*info).next.as_deref_mut() {
                Some(next) => info = next,
                None => return &mut *rule,
            }
        }
    }
}

fn init_line_info(
    prefix: Option<&'static str>,
    name: &[u8],
    line: BString,
    regex: Option<Box<libc::regex_t>>,
) -> &'static mut LineInfo {
    let rules = LINE_RULE.get();

    if rules.len() >= SYNTAX_COMBINATION_BASE as usize {
        die!("Failed to allocate line info");
    }

    if rules.is_empty() {
        /* The builtin line types are all registered at start-up: one exact allocation
         * instead of doubling past them (C: chunks of 8 `struct line_rule`). */
        rules.reserve_exact(LINE_INFO.len());
    } else if rules.len() == rules.capacity() {
        /* Custom rules (`color "..." ...`) are few: grow by 8 like C, not by doubling. */
        rules.reserve_exact(8);
    }
    rules.push(LineRule { name: name.to_vec(), by_name: false, line, regex, info: LineInfo::new(prefix) });
    let info: *mut LineInfo = &mut rules.last_mut().unwrap().info;
    unsafe { &mut *info }
}

/// `INIT_BUILTIN_LINE_INFO` for the whole `LINE_INFO` table.
fn init_builtin_line_info() {
    for (name, line) in LINE_INFO.iter() {
        init_line_info(None, name.as_bytes(), line.to_vec(), None);
    }
    for (type_, fg, bg) in SYNTAX_COLORS {
        let info = &mut LINE_RULE.get()[type_.index()].info;

        (info.fg, info.bg) = (fg, bg);
    }
    update_line_matcher();
}

/// C `find_line_rule(query)`: the index of the matching rule.
fn find_line_rule(query: &LineRule) -> Option<usize> {
    if LINE_RULE.get().is_empty() {
        init_builtin_line_info();
    }

    for (type_, rule) in LINE_RULE.get().iter().enumerate() {
        if !query.name.is_empty() && enum_equals(&rule.name, &query.name) {
            return Some(type_);
        }

        if !query.line.is_empty()
            && query.line.len() == rule.line.len()
            && strncasecmp(&rule.line, &query.line, rule.line.len()) == 0
        {
            return Some(type_);
        }
    }

    None
}

/// C `add_line_rule(prefix, query)`.  Takes ownership of the query's `line`/`regex` when a
/// new rule is created.  `None` when a named rule does not exist.
pub fn add_line_rule(prefix: Option<&'static str>, mut query: LineRule) -> Option<&'static mut LineInfo> {
    let Some(type_) = find_line_rule(&query) else {
        if query.by_name {
            return None;
        }

        let info = init_line_info(prefix, b"", std::mem::take(&mut query.line), query.regex.take());
        update_line_matcher();
        return Some(info);
    };

    /* When a rule already exists and we are just adding view-specific
     * colors, query->line and query->regex can be freed. */
    drop(query);

    let mut info: *mut LineInfo = &mut LINE_RULE.get()[type_].info;
    unsafe {
        loop {
            if same_prefix((*info).prefix, prefix) {
                return Some(&mut *info);
            }
            match (*info).next.as_deref_mut() {
                Some(next) => info = next,
                None => break,
            }
        }

        /* C: calloc(), i.e. fg and bg are 0 (COLOR_BLACK) until the caller sets them. */
        (*info).next = Some(Box::new(LineInfo { next: None, prefix, fg: 0, bg: 0, attr: 0, color_pair: 0 }));
        (*info).next.as_deref_mut()
    }
}

/// C `foreach_line_rule(visitor, data)`; the closure replaces `visitor` + `data`.
/// Stops and returns false when the visitor returns false.
pub fn foreach_line_rule(visitor: &mut dyn FnMut(&LineRule) -> bool) -> bool {
    let mut type_ = 0;

    while type_ < LINE_RULE.get().len() {
        let rule = detach(&LINE_RULE.get()[type_]);

        if !visitor(rule) {
            return false;
        }
        type_ += 1;
    }

    true
}

/// The line info a `color_pair[]` entry points to.
fn color_pair_info(pair: (u32, u32)) -> Option<&'static LineInfo> {
    if let Some(index) = pair.0.checked_sub(SYNTAX_COMBINATION_BASE as u32) {
        return SYNTAX_COMBINATION.get().get(index as usize);
    }
    let mut info = Some(&LINE_RULE.get().get(pair.0 as usize)?.info);

    for _ in 0..pair.1 {
        info = info?.next.as_deref();
    }
    info
}

fn init_line_info_color_pair(info: &mut LineInfo, id: (u32, u32), default_bg: i32, default_fg: i32) {
    let bg = if info.bg == COLOR_DEFAULT { default_bg } else { info.bg };
    let fg = if info.fg == COLOR_DEFAULT { default_fg } else { info.fg };
    let color_pair = COLOR_PAIR.get();

    for (i, &pair) in color_pair.iter().enumerate() {
        /* C compares through the stored pointers; `id` is this very info. */
        let (pair_fg, pair_bg) = if pair == id {
            (info.fg, info.bg)
        } else {
            match color_pair_info(pair) {
                Some(other) => (other.fg, other.bg),
                None => continue,
            }
        };

        if pair_fg == info.fg && pair_bg == info.bg {
            info.color_pair = i as i32;
            return;
        }
    }

    color_pair.push(id);
    info.color_pair = color_pair.len() as i32 - 1;
    curses::init_pair(color_id(info.color_pair) as libc::c_short, fg as libc::c_short, bg as libc::c_short);
}

pub fn init_colors() {
    let no_color = getenv("NO_COLOR");
    let mut query = LineRule::query();
    query.name = b"default".to_vec();
    query.by_name = true;
    let rule = find_line_rule(&query);
    let mut default_bg = rule.map_or(curses::COLOR_BLACK, |type_| LINE_RULE.get()[type_].info.bg);
    let mut default_fg = rule.map_or(curses::COLOR_WHITE, |type_| LINE_RULE.get()[type_].info.fg);

    /* XXX: Even if the terminal does not support colors (e.g.
     * TERM=dumb) init_colors() must ensure that the built-in rules
     * have been initialized. This is done by the above call to
     * find_line_rule(). */
    if !curses::has_colors() || no_color.is_some_and(|no_color| !no_color.is_empty()) {
        return;
    }

    curses::start_color();

    if curses::assume_default_colors(default_fg, default_bg) == curses::ERR {
        default_bg = curses::COLOR_BLACK;
        default_fg = curses::COLOR_WHITE;
    }

    let has_syntax_colors = curses::COLORS() >= 256;

    for type_ in 0..LINE_RULE.get().len() {
        /* They would only use up the few color pairs of the terminal. */
        if !has_syntax_colors && (LINE_SYNTAX_KEYWORD.index()..LINE_NONE.index()).contains(&type_) {
            continue;
        }

        let mut info: *mut LineInfo = &mut LINE_RULE.get()[type_].info;
        let mut position = 0u32;

        loop {
            let current = unsafe { &mut *info };
            init_line_info_color_pair(current, (type_ as u32, position), default_bg, default_fg);
            match current.next.as_deref_mut() {
                Some(next) => info = next,
                None => break,
            }
            position += 1;
        }
    }

    if has_syntax_colors {
        init_syntax_combinations(default_bg, default_fg);
    }
}

fn init_syntax_combinations(default_bg: i32, default_fg: i32) {
    let diff_view = Some("diff");
    let combinations = SYNTAX_COMBINATION.get();

    combinations.clear();
    for line in LINE_SYNTAX_ADD.0..LINE_NONE.0 {
        for token in LINE_SYNTAX_KEYWORD.0..LINE_SYNTAX_ADD.0 {
            let line = get_line_info(diff_view, LineType(line));
            let token = get_line_info(diff_view, LineType(token));
            let mut info = LineInfo::new(None);

            info.fg = if token.fg == COLOR_DEFAULT { line.fg } else { token.fg };
            info.bg = line.bg;
            info.attr = line.attr | token.attr;
            combinations.push(info);
        }
    }
    for (index, info) in combinations.iter_mut().enumerate() {
        init_line_info_color_pair(info, (SYNTAX_COMBINATION_BASE as u32 + index as u32, 0), default_bg, default_fg);
    }
}

/// `COLOR_ID(line_type)`: color IDs must be 1 or higher. [GH #15]
#[inline]
pub const fn color_id(color_pair: i32) -> i32 {
    color_pair + 1
}

#[inline]
pub fn get_line_color(prefix: Option<&'static str>, type_: LineType) -> i32 {
    color_id(get_line_info(prefix, type_).color_pair)
}

#[inline]
pub fn get_line_attr(prefix: Option<&'static str>, type_: LineType) -> curses::attr_t {
    let info = get_line_info(prefix, type_);
    curses::COLOR_PAIR(color_id(info.color_pair)) | info.attr as curses::attr_t
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The C loop: the first rule whose prefix the line starts with, ignoring case.
    fn get_line_type_naive(line: &[u8]) -> LineType {
        for (index, rule) in LINE_RULE.get().iter().enumerate() {
            let prefix = &rule.line;

            if !prefix.is_empty() && line.len() >= prefix.len() && line[..prefix.len()].eq_ignore_ascii_case(prefix) {
                return LineType(index as u16);
            }
        }
        LINE_DEFAULT
    }

    #[test]
    fn line_type_matcher() {
        add_line_rule(None, LineRule { name: Vec::new(), by_name: false, line: b"    ODD-Tag".to_vec(), regex: None, info: LineInfo::new(None) });
        add_line_rule(None, LineRule { name: Vec::new(), by_name: false, line: b"@x".to_vec(), regex: None, info: LineInfo::new(None) });

        let prefixes: Vec<Vec<u8>> = LINE_RULE.get().iter().map(|rule| rule.line.clone()).collect();
        let mut lines: Vec<Vec<u8>> = vec![b"".to_vec(), b" ".to_vec(), b"+".to_vec(), b"-x".to_vec(), b"\xff\xfe".to_vec()];

        for prefix in &prefixes {
            for cut in 0..=prefix.len() {
                lines.push(prefix[..cut].to_vec());
                lines.push([&prefix[..cut], b"zz"].concat());
            }
            lines.push(prefix.to_ascii_uppercase());
            lines.push(prefix.to_ascii_lowercase());
            lines.push([&prefix[..], b" and more text"].concat());
            let mut altered = prefix.clone();
            for pos in 0..altered.len() {
                let saved = altered[pos];
                altered[pos] = saved ^ 0x20;
                lines.push(altered.clone());
                altered[pos] = 0;
                lines.push(altered.clone());
                altered[pos] = saved;
            }
        }

        for line in &lines {
            assert_eq!(get_line_type(line), get_line_type_naive(line), "line {:?}", String::from_utf8_lossy(line));
        }
    }
}
