//! line.c / line.h — line types, line rules and colors.
//!
//! `enum line_type` is the `u16` newtype [`LineType`]: the built-in types are associated
//! constants (`LineType::DIFF_ADD`, also `LINE_DIFF_ADD`), custom types created by `color`
//! commands are appended at run time and get the next free numbers (starting at the value of
//! `LINE_NONE`, exactly like the C `line_rule[]` index does).

use crate::curses;
use crate::refdb::Ref;
use crate::string::BString;
use crate::tig::COLOR_DEFAULT;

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
    /// `LINE_NONE`: one past the built-in types (custom line rules are numbered from here on!).
    pub const NONE: LineType = LineType(83);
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
pub const LINE_NONE: LineType = LineType::NONE;

/// `LINE_INFO`: `(name, line prefix)` of the built-in line types, in `enum line_type` order.
pub static LINE_INFO: [(&str, &[u8]); 83] = [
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
];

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
    /// The start of line to match (`linelen` is `line.len()`).
    pub line: BString,
    /// Pre-compiled regexp (`regcomp`), owned by the rule.
    pub regex: Option<Box<libc::regex_t>>,
    /// List of line info matching this rule.
    pub info: LineInfo,
}

impl LineRule {
    /// An empty query.
    pub fn query() -> LineRule {
        LineRule { name: Vec::new(), line: Vec::new(), regex: None, info: LineInfo::new(None) }
    }
}

/// C `get_line_type(line)`: classify a line of pager/diff output.
pub fn get_line_type(line: &[u8]) -> LineType {
    todo!("get_line_type")
}

pub fn get_line_type_from_ref(ref_: &Ref) -> LineType {
    todo!("get_line_type_from_ref")
}

/// C `get_line_type_name(type)`: the rule's name (`"DIFF_HEADER"`, `""` for custom rules).
pub fn get_line_type_name(type_: LineType) -> &'static [u8] {
    todo!("get_line_type_name")
}

/// C `get_line_info(prefix, type)`: the info for `prefix` or the rule's default info.
pub fn get_line_info(prefix: Option<&'static str>, type_: LineType) -> &'static mut LineInfo {
    todo!("get_line_info")
}

/// C `add_line_rule(prefix, query)`.  Takes ownership of the query's `line`/`regex` when a
/// new rule is created.  `None` when a named rule does not exist.
pub fn add_line_rule(prefix: Option<&'static str>, query: LineRule) -> Option<&'static mut LineInfo> {
    todo!("add_line_rule")
}

pub fn init_colors() {
    todo!("init_colors")
}

/// C `foreach_line_rule(visitor, data)`; the closure replaces `visitor` + `data`.
/// Stops and returns false when the visitor returns false.
pub fn foreach_line_rule(visitor: &mut dyn FnMut(&LineRule) -> bool) -> bool {
    todo!("foreach_line_rule")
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
