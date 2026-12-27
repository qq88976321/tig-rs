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

//! types.c / types.h — option enumerations and their name maps.
//!
//! Every C enum from `ENUM_INFO` is a `#[repr(i32)]` Rust enum whose variants carry the C
//! suffix names (`Date::RELATIVE_COMPACT`); the full C names exist as constants
//! (`DATE_RELATIVE_COMPACT`).  `xxx_map` -> `XXX_MAP` (`&'static EnumMap`).
//! The enum tables below are generated from `include/tig/types.h`.

use crate::string::{ascii_tolower, ascii_toupper, BString};
use crate::tig::SIZEOF_STR;

/*
 * Enumerations
 */

/// `struct enum_map_entry`.
#[derive(Clone, Copy, Debug)]
pub struct EnumMapEntry {
    pub name: &'static str,
    pub namelen: usize,
    pub value: i32,
}

impl EnumMapEntry {
    /// `ENUM_MAP_ENTRY(name, value)`.
    pub const fn new(name: &'static str, value: i32) -> EnumMapEntry {
        EnumMapEntry { name, namelen: name.len(), value }
    }
}

/// `struct enum_map`; `map->size` is `map.entries.len()` / [`EnumMap::size`].
#[derive(Clone, Copy, Debug)]
pub struct EnumMap {
    pub entries: &'static [EnumMapEntry],
}

impl EnumMap {
    #[inline]
    pub fn size(&self) -> usize {
        self.entries.len()
    }
}

/// `string_enum_sep(x)`.
#[inline]
pub fn string_enum_sep(x: u8) -> bool {
    x == b'-' || x == b'_'
}

/// C `string_enum_compare(str1, str2, len)`: case-insensitive, `-` == `_`.
/// Bytes beyond the end of either slice read as NUL (as C would see the terminator).
pub fn string_enum_compare(str1: &[u8], str2: &[u8], len: usize) -> i32 {
    /* Diff-Header == DIFF_HEADER */
    for i in 0..len {
        let c1 = str1.get(i).copied().unwrap_or(0);
        let c2 = str2.get(i).copied().unwrap_or(0);
        if ascii_toupper(c1 as i32) == ascii_toupper(c2 as i32) {
            continue;
        }
        if string_enum_sep(c1) && string_enum_sep(c2) {
            continue;
        }
        return c1 as i8 as i32 - c2 as i8 as i32;
    }
    0
}

/// `enum_equals(entry, str, len)` with `entry_name` = `entry.name[..entry.namelen]` and
/// `str` already cut to `len` bytes.
#[inline]
pub fn enum_equals(entry_name: &[u8], str: &[u8]) -> bool {
    entry_name.len() == str.len() && string_enum_compare(entry_name, str, str.len()) == 0
}

/// `enum_equals_static(str, name, namelen)`.
#[inline]
pub fn enum_equals_static(str: &str, name: &[u8]) -> bool {
    name.len() == str.len() && string_enum_compare(str.as_bytes(), name, name.len()) == 0
}

/// `enum_equals_prefix(entry, name, namelen)`: `name` starts with the entry name followed by
/// a `-`/`_` separator.
#[inline]
pub fn enum_equals_prefix(entry_name: &[u8], name: &[u8]) -> bool {
    name.len() > entry_name.len()
        && string_enum_sep(name[entry_name.len()])
        && enum_equals(entry_name, &name[..entry_name.len()])
}

/// C `enum_name_copy(buf, bufsize, name)`: lower-case `name` with separators turned into
/// `-`, limited to `bufsize - 1` bytes.  Overwrites `buf`.
pub fn enum_name_copy(buf: &mut BString, bufsize: usize, name: &[u8]) -> bool {
    buf.clear();
    let mut bufpos = 0;
    while bufpos < name.len() && name[bufpos] != 0 && bufpos < bufsize - 1 {
        let mut c = ascii_tolower(name[bufpos] as i32) as u8;
        if string_enum_sep(c) {
            c = b'-';
        }
        buf.push(c);
        bufpos += 1;
    }
    bufpos < bufsize
}

/// C `enum_name(name)`: the option-file spelling of an enum/request/line name
/// (`"RELATIVE_COMPACT"` -> `"relative-compact"`).  Returns an owned string (C: static buffer).
pub fn enum_name(name: impl AsRef<[u8]>) -> BString {
    let mut buf = BString::new();
    enum_name_copy(&mut buf, SIZEOF_STR, name.as_ref());
    buf
}

/// C `enum_name_prefixed(buf, bufsize, prefix, name)`.
pub fn enum_name_prefixed(buf: &mut BString, bufsize: usize, prefix: &[u8], name: &[u8]) -> bool {
    if !prefix.is_empty() {
        let mut prefixed = BString::new();
        if !string_format!(prefixed, SIZEOF_STR, "%s-%s", prefix, name) {
            return false;
        }
        return enum_name_copy(buf, bufsize, &prefixed);
    }
    enum_name_copy(buf, bufsize, name)
}

/// C `find_enum_map(type)`: `type` is the C enum name without `enum ` (`"author"`, ...).
pub fn find_enum_map(type_: &[u8]) -> Option<&'static EnumMap> {
    ENUM_MAPPINGS.iter().find(|(name, _)| name.as_bytes() == type_).map(|(_, map)| *map)
}

/// C `map_enum_do(map, map_size, &value, name)` / `map_enum(&value, map, name)`.
pub fn map_enum_do(map: &[EnumMapEntry], value: &mut i32, name: &[u8]) -> bool {
    for entry in map {
        if enum_equals(entry.name.as_bytes(), name) {
            *value = entry.value;
            return true;
        }
    }
    false
}

/// `map_enum(attr, map, name)`.
#[inline]
pub fn map_enum(value: &mut i32, map: &[EnumMapEntry], name: &[u8]) -> bool {
    map_enum_do(map, value, name)
}

/// `enum author` (`AUTHOR_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum Author {
    #[default]
    NO = 0,
    FULL = 1,
    ABBREVIATED = 2,
    EMAIL = 3,
    EMAIL_USER = 4,
}
pub const AUTHOR_NO: Author = Author::NO;
pub const AUTHOR_FULL: Author = Author::FULL;
pub const AUTHOR_ABBREVIATED: Author = Author::ABBREVIATED;
pub const AUTHOR_EMAIL: Author = Author::EMAIL;
pub const AUTHOR_EMAIL_USER: Author = Author::EMAIL_USER;
impl Author {
    pub const COUNT: usize = 5;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> Author {
        match value {
            0 => Author::NO,
            1 => Author::FULL,
            2 => Author::ABBREVIATED,
            3 => Author::EMAIL,
            4 => Author::EMAIL_USER,
            _ => Author::NO,
        }
    }
}
static AUTHOR_MAP_ENTRIES: [EnumMapEntry; 5] = [
    EnumMapEntry::new("NO", Author::NO as i32),
    EnumMapEntry::new("FULL", Author::FULL as i32),
    EnumMapEntry::new("ABBREVIATED", Author::ABBREVIATED as i32),
    EnumMapEntry::new("EMAIL", Author::EMAIL as i32),
    EnumMapEntry::new("EMAIL_USER", Author::EMAIL_USER as i32),
];
/// `author_map`.
pub static AUTHOR_MAP: EnumMap = EnumMap { entries: &AUTHOR_MAP_ENTRIES };

/// `enum commit_order` (`COMMIT_ORDER_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum CommitOrder {
    #[default]
    AUTO = 0,
    DEFAULT = 1,
    TOPO = 2,
    DATE = 3,
    AUTHOR_DATE = 4,
    REVERSE = 5,
}
pub const COMMIT_ORDER_AUTO: CommitOrder = CommitOrder::AUTO;
pub const COMMIT_ORDER_DEFAULT: CommitOrder = CommitOrder::DEFAULT;
pub const COMMIT_ORDER_TOPO: CommitOrder = CommitOrder::TOPO;
pub const COMMIT_ORDER_DATE: CommitOrder = CommitOrder::DATE;
pub const COMMIT_ORDER_AUTHOR_DATE: CommitOrder = CommitOrder::AUTHOR_DATE;
pub const COMMIT_ORDER_REVERSE: CommitOrder = CommitOrder::REVERSE;
impl CommitOrder {
    pub const COUNT: usize = 6;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> CommitOrder {
        match value {
            0 => CommitOrder::AUTO,
            1 => CommitOrder::DEFAULT,
            2 => CommitOrder::TOPO,
            3 => CommitOrder::DATE,
            4 => CommitOrder::AUTHOR_DATE,
            5 => CommitOrder::REVERSE,
            _ => CommitOrder::AUTO,
        }
    }
}
static COMMIT_ORDER_MAP_ENTRIES: [EnumMapEntry; 6] = [
    EnumMapEntry::new("AUTO", CommitOrder::AUTO as i32),
    EnumMapEntry::new("DEFAULT", CommitOrder::DEFAULT as i32),
    EnumMapEntry::new("TOPO", CommitOrder::TOPO as i32),
    EnumMapEntry::new("DATE", CommitOrder::DATE as i32),
    EnumMapEntry::new("AUTHOR_DATE", CommitOrder::AUTHOR_DATE as i32),
    EnumMapEntry::new("REVERSE", CommitOrder::REVERSE as i32),
];
/// `commit_order_map`.
pub static COMMIT_ORDER_MAP: EnumMap = EnumMap { entries: &COMMIT_ORDER_MAP_ENTRIES };

/// `enum date` (`DATE_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum Date {
    #[default]
    NO = 0,
    DEFAULT = 1,
    RELATIVE = 2,
    RELATIVE_COMPACT = 3,
    CUSTOM = 4,
}
pub const DATE_NO: Date = Date::NO;
pub const DATE_DEFAULT: Date = Date::DEFAULT;
pub const DATE_RELATIVE: Date = Date::RELATIVE;
pub const DATE_RELATIVE_COMPACT: Date = Date::RELATIVE_COMPACT;
pub const DATE_CUSTOM: Date = Date::CUSTOM;
impl Date {
    pub const COUNT: usize = 5;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> Date {
        match value {
            0 => Date::NO,
            1 => Date::DEFAULT,
            2 => Date::RELATIVE,
            3 => Date::RELATIVE_COMPACT,
            4 => Date::CUSTOM,
            _ => Date::NO,
        }
    }
}
static DATE_MAP_ENTRIES: [EnumMapEntry; 5] = [
    EnumMapEntry::new("NO", Date::NO as i32),
    EnumMapEntry::new("DEFAULT", Date::DEFAULT as i32),
    EnumMapEntry::new("RELATIVE", Date::RELATIVE as i32),
    EnumMapEntry::new("RELATIVE_COMPACT", Date::RELATIVE_COMPACT as i32),
    EnumMapEntry::new("CUSTOM", Date::CUSTOM as i32),
];
/// `date_map`.
pub static DATE_MAP: EnumMap = EnumMap { entries: &DATE_MAP_ENTRIES };

/// `enum file_size` (`FILE_SIZE_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum FileSize {
    #[default]
    NO = 0,
    DEFAULT = 1,
    UNITS = 2,
}
pub const FILE_SIZE_NO: FileSize = FileSize::NO;
pub const FILE_SIZE_DEFAULT: FileSize = FileSize::DEFAULT;
pub const FILE_SIZE_UNITS: FileSize = FileSize::UNITS;
impl FileSize {
    pub const COUNT: usize = 3;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> FileSize {
        match value {
            0 => FileSize::NO,
            1 => FileSize::DEFAULT,
            2 => FileSize::UNITS,
            _ => FileSize::NO,
        }
    }
}
static FILE_SIZE_MAP_ENTRIES: [EnumMapEntry; 3] = [
    EnumMapEntry::new("NO", FileSize::NO as i32),
    EnumMapEntry::new("DEFAULT", FileSize::DEFAULT as i32),
    EnumMapEntry::new("UNITS", FileSize::UNITS as i32),
];
/// `file_size_map`.
pub static FILE_SIZE_MAP: EnumMap = EnumMap { entries: &FILE_SIZE_MAP_ENTRIES };

/// `enum filename` (`FILENAME_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum Filename {
    #[default]
    NO = 0,
    AUTO = 1,
    ALWAYS = 2,
}
pub const FILENAME_NO: Filename = Filename::NO;
pub const FILENAME_AUTO: Filename = Filename::AUTO;
pub const FILENAME_ALWAYS: Filename = Filename::ALWAYS;
impl Filename {
    pub const COUNT: usize = 3;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> Filename {
        match value {
            0 => Filename::NO,
            1 => Filename::AUTO,
            2 => Filename::ALWAYS,
            _ => Filename::NO,
        }
    }
}
static FILENAME_MAP_ENTRIES: [EnumMapEntry; 3] = [
    EnumMapEntry::new("NO", Filename::NO as i32),
    EnumMapEntry::new("AUTO", Filename::AUTO as i32),
    EnumMapEntry::new("ALWAYS", Filename::ALWAYS as i32),
];
/// `filename_map`.
pub static FILENAME_MAP: EnumMap = EnumMap { entries: &FILENAME_MAP_ENTRIES };

/// `enum graphic` (`GRAPHIC_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum Graphic {
    #[default]
    ASCII = 0,
    DEFAULT = 1,
    UTF_8 = 2,
}
pub const GRAPHIC_ASCII: Graphic = Graphic::ASCII;
pub const GRAPHIC_DEFAULT: Graphic = Graphic::DEFAULT;
pub const GRAPHIC_UTF_8: Graphic = Graphic::UTF_8;
impl Graphic {
    pub const COUNT: usize = 3;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> Graphic {
        match value {
            0 => Graphic::ASCII,
            1 => Graphic::DEFAULT,
            2 => Graphic::UTF_8,
            _ => Graphic::ASCII,
        }
    }
}
static GRAPHIC_MAP_ENTRIES: [EnumMapEntry; 3] = [
    EnumMapEntry::new("ASCII", Graphic::ASCII as i32),
    EnumMapEntry::new("DEFAULT", Graphic::DEFAULT as i32),
    EnumMapEntry::new("UTF_8", Graphic::UTF_8 as i32),
];
/// `graphic_map`.
pub static GRAPHIC_MAP: EnumMap = EnumMap { entries: &GRAPHIC_MAP_ENTRIES };

/// `enum graph_display` (`GRAPH_DISPLAY_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum GraphDisplay {
    #[default]
    NO = 0,
    V2 = 1,
    /// Upstream PR #945: graph v2 with horizontal lines drawn over vertical ones.
    V2_HORIZONTAL_CROSSOVER = 2,
    V1 = 3,
}
pub const GRAPH_DISPLAY_NO: GraphDisplay = GraphDisplay::NO;
pub const GRAPH_DISPLAY_V2: GraphDisplay = GraphDisplay::V2;
pub const GRAPH_DISPLAY_V2_HORIZONTAL_CROSSOVER: GraphDisplay = GraphDisplay::V2_HORIZONTAL_CROSSOVER;
pub const GRAPH_DISPLAY_V1: GraphDisplay = GraphDisplay::V1;
impl GraphDisplay {
    pub const COUNT: usize = 4;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> GraphDisplay {
        match value {
            0 => GraphDisplay::NO,
            1 => GraphDisplay::V2,
            2 => GraphDisplay::V2_HORIZONTAL_CROSSOVER,
            3 => GraphDisplay::V1,
            _ => GraphDisplay::NO,
        }
    }
}
static GRAPH_DISPLAY_MAP_ENTRIES: [EnumMapEntry; 4] = [
    EnumMapEntry::new("NO", GraphDisplay::NO as i32),
    EnumMapEntry::new("V2", GraphDisplay::V2 as i32),
    EnumMapEntry::new("V2_HORIZONTAL_CROSSOVER", GraphDisplay::V2_HORIZONTAL_CROSSOVER as i32),
    EnumMapEntry::new("V1", GraphDisplay::V1 as i32),
];
/// `graph_display_map`.
pub static GRAPH_DISPLAY_MAP: EnumMap = EnumMap { entries: &GRAPH_DISPLAY_MAP_ENTRIES };

/// `diff-layout` (not in upstream): how the diff view shows the old and the new lines.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(i32)]
pub enum DiffLayout {
    #[default]
    UNIFIED = 0,
    SIDE_BY_SIDE = 1,
}
static DIFF_LAYOUT_MAP_ENTRIES: [EnumMapEntry; 2] =
    [EnumMapEntry::new("UNIFIED", DiffLayout::UNIFIED as i32), EnumMapEntry::new("SIDE_BY_SIDE", DiffLayout::SIDE_BY_SIDE as i32)];
pub static DIFF_LAYOUT_MAP: EnumMap = EnumMap { entries: &DIFF_LAYOUT_MAP_ENTRIES };

/// What reads the history for the main view (not in upstream).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum HistoryReader {
    #[default]
    GIT = 0,
    BUILTIN = 1,
}
static HISTORY_READER_MAP_ENTRIES: [EnumMapEntry; 2] =
    [EnumMapEntry::new("GIT", HistoryReader::GIT as i32), EnumMapEntry::new("BUILTIN", HistoryReader::BUILTIN as i32)];
pub static HISTORY_READER_MAP: EnumMap = EnumMap { entries: &HISTORY_READER_MAP_ENTRIES };

/// `enum ignore_case` (`IGNORE_CASE_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum IgnoreCase {
    #[default]
    NO = 0,
    YES = 1,
    SMART_CASE = 2,
}
pub const IGNORE_CASE_NO: IgnoreCase = IgnoreCase::NO;
pub const IGNORE_CASE_YES: IgnoreCase = IgnoreCase::YES;
pub const IGNORE_CASE_SMART_CASE: IgnoreCase = IgnoreCase::SMART_CASE;
impl IgnoreCase {
    pub const COUNT: usize = 3;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> IgnoreCase {
        match value {
            0 => IgnoreCase::NO,
            1 => IgnoreCase::YES,
            2 => IgnoreCase::SMART_CASE,
            _ => IgnoreCase::NO,
        }
    }
}
static IGNORE_CASE_MAP_ENTRIES: [EnumMapEntry; 3] = [
    EnumMapEntry::new("NO", IgnoreCase::NO as i32),
    EnumMapEntry::new("YES", IgnoreCase::YES as i32),
    EnumMapEntry::new("SMART_CASE", IgnoreCase::SMART_CASE as i32),
];
/// `ignore_case_map`.
pub static IGNORE_CASE_MAP: EnumMap = EnumMap { entries: &IGNORE_CASE_MAP_ENTRIES };

/// `enum ignore_space` (`IGNORE_SPACE_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum IgnoreSpace {
    #[default]
    NO = 0,
    ALL = 1,
    SOME = 2,
    AT_EOL = 3,
}
pub const IGNORE_SPACE_NO: IgnoreSpace = IgnoreSpace::NO;
pub const IGNORE_SPACE_ALL: IgnoreSpace = IgnoreSpace::ALL;
pub const IGNORE_SPACE_SOME: IgnoreSpace = IgnoreSpace::SOME;
pub const IGNORE_SPACE_AT_EOL: IgnoreSpace = IgnoreSpace::AT_EOL;
impl IgnoreSpace {
    pub const COUNT: usize = 4;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> IgnoreSpace {
        match value {
            0 => IgnoreSpace::NO,
            1 => IgnoreSpace::ALL,
            2 => IgnoreSpace::SOME,
            3 => IgnoreSpace::AT_EOL,
            _ => IgnoreSpace::NO,
        }
    }
}
static IGNORE_SPACE_MAP_ENTRIES: [EnumMapEntry; 4] = [
    EnumMapEntry::new("NO", IgnoreSpace::NO as i32),
    EnumMapEntry::new("ALL", IgnoreSpace::ALL as i32),
    EnumMapEntry::new("SOME", IgnoreSpace::SOME as i32),
    EnumMapEntry::new("AT_EOL", IgnoreSpace::AT_EOL as i32),
];
/// `ignore_space_map`.
pub static IGNORE_SPACE_MAP: EnumMap = EnumMap { entries: &IGNORE_SPACE_MAP_ENTRIES };

/// `enum vertical_split` (`VERTICAL_SPLIT_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum VerticalSplit {
    #[default]
    HORIZONTAL = 0,
    VERTICAL = 1,
    AUTO = 2,
}
pub const VERTICAL_SPLIT_HORIZONTAL: VerticalSplit = VerticalSplit::HORIZONTAL;
pub const VERTICAL_SPLIT_VERTICAL: VerticalSplit = VerticalSplit::VERTICAL;
pub const VERTICAL_SPLIT_AUTO: VerticalSplit = VerticalSplit::AUTO;
impl VerticalSplit {
    pub const COUNT: usize = 3;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> VerticalSplit {
        match value {
            0 => VerticalSplit::HORIZONTAL,
            1 => VerticalSplit::VERTICAL,
            2 => VerticalSplit::AUTO,
            _ => VerticalSplit::HORIZONTAL,
        }
    }
}
static VERTICAL_SPLIT_MAP_ENTRIES: [EnumMapEntry; 3] = [
    EnumMapEntry::new("HORIZONTAL", VerticalSplit::HORIZONTAL as i32),
    EnumMapEntry::new("VERTICAL", VerticalSplit::VERTICAL as i32),
    EnumMapEntry::new("AUTO", VerticalSplit::AUTO as i32),
];
/// `vertical_split_map`.
pub static VERTICAL_SPLIT_MAP: EnumMap = EnumMap { entries: &VERTICAL_SPLIT_MAP_ENTRIES };

/// `enum view_column_type` (`VIEW_COLUMN_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum ViewColumnType {
    #[default]
    AUTHOR = 0,
    COMMITTER = 1,
    COMMIT_TITLE = 2,
    DATE = 3,
    FILE_NAME = 4,
    FILE_SIZE = 5,
    ID = 6,
    LINE_NUMBER = 7,
    MODE = 8,
    REF = 9,
    SECTION = 10,
    STATUS = 11,
    TEXT = 12,
}
pub const VIEW_COLUMN_AUTHOR: ViewColumnType = ViewColumnType::AUTHOR;
pub const VIEW_COLUMN_COMMITTER: ViewColumnType = ViewColumnType::COMMITTER;
pub const VIEW_COLUMN_COMMIT_TITLE: ViewColumnType = ViewColumnType::COMMIT_TITLE;
pub const VIEW_COLUMN_DATE: ViewColumnType = ViewColumnType::DATE;
pub const VIEW_COLUMN_FILE_NAME: ViewColumnType = ViewColumnType::FILE_NAME;
pub const VIEW_COLUMN_FILE_SIZE: ViewColumnType = ViewColumnType::FILE_SIZE;
pub const VIEW_COLUMN_ID: ViewColumnType = ViewColumnType::ID;
pub const VIEW_COLUMN_LINE_NUMBER: ViewColumnType = ViewColumnType::LINE_NUMBER;
pub const VIEW_COLUMN_MODE: ViewColumnType = ViewColumnType::MODE;
pub const VIEW_COLUMN_REF: ViewColumnType = ViewColumnType::REF;
pub const VIEW_COLUMN_SECTION: ViewColumnType = ViewColumnType::SECTION;
pub const VIEW_COLUMN_STATUS: ViewColumnType = ViewColumnType::STATUS;
pub const VIEW_COLUMN_TEXT: ViewColumnType = ViewColumnType::TEXT;
impl ViewColumnType {
    pub const COUNT: usize = 13;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> ViewColumnType {
        match value {
            0 => ViewColumnType::AUTHOR,
            1 => ViewColumnType::COMMITTER,
            2 => ViewColumnType::COMMIT_TITLE,
            3 => ViewColumnType::DATE,
            4 => ViewColumnType::FILE_NAME,
            5 => ViewColumnType::FILE_SIZE,
            6 => ViewColumnType::ID,
            7 => ViewColumnType::LINE_NUMBER,
            8 => ViewColumnType::MODE,
            9 => ViewColumnType::REF,
            10 => ViewColumnType::SECTION,
            11 => ViewColumnType::STATUS,
            12 => ViewColumnType::TEXT,
            _ => ViewColumnType::AUTHOR,
        }
    }
}
static VIEW_COLUMN_TYPE_MAP_ENTRIES: [EnumMapEntry; 13] = [
    EnumMapEntry::new("AUTHOR", ViewColumnType::AUTHOR as i32),
    EnumMapEntry::new("COMMITTER", ViewColumnType::COMMITTER as i32),
    EnumMapEntry::new("COMMIT_TITLE", ViewColumnType::COMMIT_TITLE as i32),
    EnumMapEntry::new("DATE", ViewColumnType::DATE as i32),
    EnumMapEntry::new("FILE_NAME", ViewColumnType::FILE_NAME as i32),
    EnumMapEntry::new("FILE_SIZE", ViewColumnType::FILE_SIZE as i32),
    EnumMapEntry::new("ID", ViewColumnType::ID as i32),
    EnumMapEntry::new("LINE_NUMBER", ViewColumnType::LINE_NUMBER as i32),
    EnumMapEntry::new("MODE", ViewColumnType::MODE as i32),
    EnumMapEntry::new("REF", ViewColumnType::REF as i32),
    EnumMapEntry::new("SECTION", ViewColumnType::SECTION as i32),
    EnumMapEntry::new("STATUS", ViewColumnType::STATUS as i32),
    EnumMapEntry::new("TEXT", ViewColumnType::TEXT as i32),
];
/// `view_column_type_map`.
pub static VIEW_COLUMN_TYPE_MAP: EnumMap = EnumMap { entries: &VIEW_COLUMN_TYPE_MAP_ENTRIES };

/// `enum reference_type` (`REFERENCE_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum ReferenceType {
    #[default]
    HEAD = 0,
    BRANCH = 1,
    TRACKED_REMOTE = 2,
    REMOTE = 3,
    TAG = 4,
    LOCAL_TAG = 5,
    REPLACE = 6,
    STASH = 7,
    NOTE = 8,
    PREFETCH = 9,
    OTHER = 10,
}
pub const REFERENCE_HEAD: ReferenceType = ReferenceType::HEAD;
pub const REFERENCE_BRANCH: ReferenceType = ReferenceType::BRANCH;
pub const REFERENCE_TRACKED_REMOTE: ReferenceType = ReferenceType::TRACKED_REMOTE;
pub const REFERENCE_REMOTE: ReferenceType = ReferenceType::REMOTE;
pub const REFERENCE_TAG: ReferenceType = ReferenceType::TAG;
pub const REFERENCE_LOCAL_TAG: ReferenceType = ReferenceType::LOCAL_TAG;
pub const REFERENCE_REPLACE: ReferenceType = ReferenceType::REPLACE;
pub const REFERENCE_STASH: ReferenceType = ReferenceType::STASH;
pub const REFERENCE_NOTE: ReferenceType = ReferenceType::NOTE;
pub const REFERENCE_PREFETCH: ReferenceType = ReferenceType::PREFETCH;
pub const REFERENCE_OTHER: ReferenceType = ReferenceType::OTHER;
impl ReferenceType {
    pub const COUNT: usize = 11;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> ReferenceType {
        match value {
            0 => ReferenceType::HEAD,
            1 => ReferenceType::BRANCH,
            2 => ReferenceType::TRACKED_REMOTE,
            3 => ReferenceType::REMOTE,
            4 => ReferenceType::TAG,
            5 => ReferenceType::LOCAL_TAG,
            6 => ReferenceType::REPLACE,
            7 => ReferenceType::STASH,
            8 => ReferenceType::NOTE,
            9 => ReferenceType::PREFETCH,
            10 => ReferenceType::OTHER,
            _ => ReferenceType::HEAD,
        }
    }
}
static REFERENCE_TYPE_MAP_ENTRIES: [EnumMapEntry; 11] = [
    EnumMapEntry::new("HEAD", ReferenceType::HEAD as i32),
    EnumMapEntry::new("BRANCH", ReferenceType::BRANCH as i32),
    EnumMapEntry::new("TRACKED_REMOTE", ReferenceType::TRACKED_REMOTE as i32),
    EnumMapEntry::new("REMOTE", ReferenceType::REMOTE as i32),
    EnumMapEntry::new("TAG", ReferenceType::TAG as i32),
    EnumMapEntry::new("LOCAL_TAG", ReferenceType::LOCAL_TAG as i32),
    EnumMapEntry::new("REPLACE", ReferenceType::REPLACE as i32),
    EnumMapEntry::new("STASH", ReferenceType::STASH as i32),
    EnumMapEntry::new("NOTE", ReferenceType::NOTE as i32),
    EnumMapEntry::new("PREFETCH", ReferenceType::PREFETCH as i32),
    EnumMapEntry::new("OTHER", ReferenceType::OTHER as i32),
];
/// `reference_type_map`.
pub static REFERENCE_TYPE_MAP: EnumMap = EnumMap { entries: &REFERENCE_TYPE_MAP_ENTRIES };

/// `enum refresh_mode` (`REFRESH_MODE_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum RefreshMode {
    #[default]
    MANUAL = 0,
    AUTO = 1,
    AFTER_COMMAND = 2,
    PERIODIC = 3,
}
pub const REFRESH_MODE_MANUAL: RefreshMode = RefreshMode::MANUAL;
pub const REFRESH_MODE_AUTO: RefreshMode = RefreshMode::AUTO;
pub const REFRESH_MODE_AFTER_COMMAND: RefreshMode = RefreshMode::AFTER_COMMAND;
pub const REFRESH_MODE_PERIODIC: RefreshMode = RefreshMode::PERIODIC;
impl RefreshMode {
    pub const COUNT: usize = 4;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> RefreshMode {
        match value {
            0 => RefreshMode::MANUAL,
            1 => RefreshMode::AUTO,
            2 => RefreshMode::AFTER_COMMAND,
            3 => RefreshMode::PERIODIC,
            _ => RefreshMode::MANUAL,
        }
    }
}
static REFRESH_MODE_MAP_ENTRIES: [EnumMapEntry; 4] = [
    EnumMapEntry::new("MANUAL", RefreshMode::MANUAL as i32),
    EnumMapEntry::new("AUTO", RefreshMode::AUTO as i32),
    EnumMapEntry::new("AFTER_COMMAND", RefreshMode::AFTER_COMMAND as i32),
    EnumMapEntry::new("PERIODIC", RefreshMode::PERIODIC as i32),
];
/// `refresh_mode_map`.
pub static REFRESH_MODE_MAP: EnumMap = EnumMap { entries: &REFRESH_MODE_MAP_ENTRIES };

/// `enum status_label` (`STATUS_LABEL_ENUM`).
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
#[repr(i32)]
pub enum StatusLabel {
    #[default]
    NO = 0,
    SHORT = 1,
    LONG = 2,
}
pub const STATUS_LABEL_NO: StatusLabel = StatusLabel::NO;
pub const STATUS_LABEL_SHORT: StatusLabel = StatusLabel::SHORT;
pub const STATUS_LABEL_LONG: StatusLabel = StatusLabel::LONG;
impl StatusLabel {
    pub const COUNT: usize = 3;
    /// Convert a C enum value (as stored in an [`EnumMap`]) back to the enum; out of range values map to the first variant.
    #[inline]
    pub fn from_i32(value: i32) -> StatusLabel {
        match value {
            0 => StatusLabel::NO,
            1 => StatusLabel::SHORT,
            2 => StatusLabel::LONG,
            _ => StatusLabel::NO,
        }
    }
}
static STATUS_LABEL_MAP_ENTRIES: [EnumMapEntry; 3] = [
    EnumMapEntry::new("NO", StatusLabel::NO as i32),
    EnumMapEntry::new("SHORT", StatusLabel::SHORT as i32),
    EnumMapEntry::new("LONG", StatusLabel::LONG as i32),
];
/// `status_label_map`.
pub static STATUS_LABEL_MAP: EnumMap = EnumMap { entries: &STATUS_LABEL_MAP_ENTRIES };

static ENUM_MAPPINGS: [(&str, &EnumMap); 16] = [
    ("author", &AUTHOR_MAP),
    ("commit_order", &COMMIT_ORDER_MAP),
    ("date", &DATE_MAP),
    ("diff_layout", &DIFF_LAYOUT_MAP),
    ("file_size", &FILE_SIZE_MAP),
    ("filename", &FILENAME_MAP),
    ("graphic", &GRAPHIC_MAP),
    ("graph_display", &GRAPH_DISPLAY_MAP),
    ("history_reader", &HISTORY_READER_MAP),
    ("ignore_case", &IGNORE_CASE_MAP),
    ("ignore_space", &IGNORE_SPACE_MAP),
    ("vertical_split", &VERTICAL_SPLIT_MAP),
    ("view_column_type", &VIEW_COLUMN_TYPE_MAP),
    ("reference_type", &REFERENCE_TYPE_MAP),
    ("refresh_mode", &REFRESH_MODE_MAP),
    ("status_label", &STATUS_LABEL_MAP),
];
