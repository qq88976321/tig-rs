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

//! view.c / view.h — the generic view: lines, columns, navigation, loading.
//!
//! See `PORTING.md` ("API notes") for the conventions.  Summary:
//!
//! * `struct view *` is [`V`] (Copy handle), `struct line *` is a line index (`usize`).
//! * `view->lines` is [`View::lines()`] (`view.line.len()`).
//! * Text lines live in `view.boxes` ([`BoxStore`]); `Line.data` is the box id.
//! * Typed rows live in `view.rows::<Row>()` ([`RowStore`]); `Line.data` is the row index.
//! * `view->private` is `view.private::<State>()`.

use std::any::Any;
use std::ops::{Deref, DerefMut};

use crate::argv::{
    argv_append, argv_copy, argv_env, argv_flag_file_filter, argv_flag_first, argv_flag_rev_filter, argv_format, argv_format_arg, argv_size, Argv,
    ArgvEnv,
};
use crate::curses::{self, WINDOW};
use crate::display::{
    apply_vertical_split, current_view, display, displayed_views, redraw_display, report_clear, resize_display, set_current_view,
    vertical_split_is_enabled, view_is_displayed,
};
use crate::draw::{draw_view_line, redraw_view, redraw_view_dirty, redraw_view_from};
use crate::graph::{Graph, GraphCanvas};
use crate::commit_graph_cache::commit_graph_cache_env;
use crate::history_reader;
use crate::io::{
    default_encoding, encoding_convert, io_can_read, io_done, io_eof, io_error, io_exec, io_get, io_kill, io_run_buf, io_strerror, Encoding, Io,
    IO_RD, IO_RD_FORWARD_STDIN, IO_RD_WITH_STDERR,
};
use crate::keys::{get_keymap, KeymapRef};
use crate::line::{
    get_line_attr, get_line_color, LineType, LINE_COMMIT, LINE_DIFF_ADD_FILE, LINE_DIFF_DEL_FILE, LINE_DIFF_HEADER, LINE_NONE, LINE_TITLE_BLUR,
    LINE_TITLE_FOCUS,
};
use crate::options::{column_option_info, find_option_info, format_option_value, opt, parse_option, OptionInfo, ViewColumnOptions};
use crate::refdb::{load_refs, ref_compare, Ref};
use crate::repo::repo;
use crate::request::*;
use crate::search::{grep_text, reset_search};
use crate::string::{cstr, memchr, strcmp, string_ncopy, string_rev_is_null, strncasecmp, strncmp, utf8_width, BString};
use crate::tig::{SIZEOF_REF, SIZEOF_STR};
use crate::types::{enum_equals, enum_name, enum_name_copy, Date, HistoryReader, ViewColumnType, VIEW_COLUMN_TYPE_MAP};
use crate::util::{
    apply_step, count_digits, get_status_message, ident_compare, mkauthor, mkdate, mkfilesize, mkmode, mkstatus, timecmp, Global, Ident,
    StatusCode, Time, SUCCESS,
};
use crate::watch::{watch_dirty, watch_update_single, Watch, WATCH_EVENT_SWITCH_VIEW, WATCH_REFS};
use crate::side_by_side::{needs_other_layout, scrolled_width, RowSides};
use crate::wrap::{rewrap_view, WrapWidth};

/*
 * Boxes: text lines with coloured cells.
 */

/// `struct box_cell`: `length` bytes of the box text drawn with line type `type_`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BoxCell {
    pub type_: LineType,
    pub length: u32,
}

impl BoxCell {
    #[inline]
    pub const fn new(type_: LineType, length: usize) -> BoxCell {
        BoxCell { type_, length: length as u32 }
    }
}

#[derive(Clone, Copy)]
struct BoxRec {
    /// Offset of the text in `BoxStore::text`.
    text: u32,
    /// Text length in bytes.
    len: u32,
    /// `BOX_SPILLED` clear: the box has exactly one cell covering the whole text and the low
    /// 16 bits are its line type.  Set: the low 31 bits index a header in `BoxStore::cells`
    /// (`length` = number of cells) which is followed by the cells.
    cell: u32,
}

const BOX_SPILLED: u32 = 1 << 31;

/// `const struct box *`: a borrowed view of one box ([`BoxStore::get`]).
#[derive(Clone, Copy, Debug)]
pub struct BoxRef<'a> {
    /// `box->text` (no NUL terminator; exactly the text).
    pub text: &'a [u8],
    single: BoxCell,
    many: Option<&'a [BoxCell]>,
}

impl<'a> BoxRef<'a> {
    /// `box->cell[0 .. box->cells]`.
    #[inline]
    pub fn cells(&self) -> &[BoxCell] {
        match self.many {
            Some(cells) => cells,
            None => std::slice::from_ref(&self.single),
        }
    }
}

/// Storage for all boxes (`struct box`) of a view: one contiguous text buffer plus one
/// 12 byte record per box.  A box consisting of a single cell that covers its whole text
/// (nearly all of them) needs no separate cell record.
///
/// The box id returned by [`BoxStore::add`] is what goes into `Line.data`.  Boxes are never
/// freed individually; `reset_view()` clears the store.
pub struct BoxStore {
    text: Vec<u8>,
    recs: Vec<BoxRec>,
    cells: Vec<BoxCell>,
    /// Line numbers in the files that a diff compares, by box id; 0 or missing for none.
    file_linenos: Vec<u32>,
    /// What the lines of a side-by-side diff show, by box id; missing for full width.
    row_sides: Vec<RowSides>,
}

impl BoxStore {
    pub const fn new() -> BoxStore {
        BoxStore { text: Vec::new(), recs: Vec::new(), cells: Vec::new(), file_linenos: Vec::new(), row_sides: Vec::new() }
    }

    /// Number of boxes.
    #[inline]
    pub fn len(&self) -> usize {
        self.recs.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.recs.is_empty()
    }

    /// Drop all boxes (keeps the allocations for the next load).
    pub fn clear(&mut self) {
        self.text.clear();
        self.recs.clear();
        self.cells.clear();
        self.file_linenos.clear();
        self.row_sides.clear();
    }

    #[inline]
    pub fn row_sides(&self, id: u32) -> RowSides {
        self.row_sides.get(id as usize).copied().unwrap_or_default()
    }

    pub fn set_row_sides(&mut self, id: u32, sides: RowSides) {
        let index = id as usize;

        if index >= self.row_sides.len() {
            self.row_sides.resize(index + 1, RowSides::default());
        }
        self.row_sides[index] = sides;
    }

    /// The line number set with [`BoxStore::set_file_lineno`], or 0.
    #[inline]
    pub fn file_lineno(&self, id: u32) -> u32 {
        self.file_linenos.get(id as usize).copied().unwrap_or(0)
    }

    pub fn set_file_lineno(&mut self, id: u32, lineno: u32) {
        let index = id as usize;

        if index >= self.file_linenos.len() {
            self.file_linenos.resize(index + 1, 0);
        }
        self.file_linenos[index] = lineno;
    }

    /// Bytes of heap memory in use (for diagnostics).
    pub fn memory_usage(&self) -> usize {
        self.text.capacity() + self.recs.capacity() * std::mem::size_of::<BoxRec>() + self.cells.capacity() * std::mem::size_of::<BoxCell>() + self.file_linenos.capacity() * std::mem::size_of::<u32>() + self.row_sides.capacity() * std::mem::size_of::<RowSides>()
    }

    fn encode_cells(&mut self, len: u32, cells: &[BoxCell]) -> Option<u32> {
        if cells.len() == 1 && cells[0].length == len {
            return Some(cells[0].type_.0 as u32);
        }
        let index = self.cells.len();
        if index + cells.len() + 1 >= BOX_SPILLED as usize {
            return None;
        }
        self.cells.push(BoxCell { type_: LineType(0), length: cells.len() as u32 });
        self.cells.extend_from_slice(cells);
        Some(BOX_SPILLED | index as u32)
    }

    /// New box with a single cell of `type_` covering `text` (C: `add_line_text_at_()` with
    /// `cells == 1`).  `None` when the store is full (4 GiB of text; treat like the C
    /// allocation failure).
    #[inline]
    pub fn add(&mut self, text: &[u8], type_: LineType) -> Option<u32> {
        let offset = self.text.len();
        if offset + text.len() > u32::MAX as usize || self.recs.len() >= (u32::MAX - 1) as usize {
            return None;
        }
        self.text.extend_from_slice(text);
        self.recs.push(BoxRec { text: offset as u32, len: text.len() as u32, cell: type_.0 as u32 });
        Some((self.recs.len() - 1) as u32)
    }

    /// New box with an explicit cell list (may be empty: such a box has text but draws
    /// nothing, as in C).
    pub fn add_cells(&mut self, text: &[u8], cells: &[BoxCell]) -> Option<u32> {
        let offset = self.text.len();
        if offset + text.len() > u32::MAX as usize || self.recs.len() >= (u32::MAX - 1) as usize {
            return None;
        }
        let cell = self.encode_cells(text.len() as u32, cells)?;
        self.text.extend_from_slice(text);
        self.recs.push(BoxRec { text: offset as u32, len: text.len() as u32, cell });
        Some((self.recs.len() - 1) as u32)
    }

    /// `box->text`.
    #[inline]
    pub fn text(&self, id: u32) -> &[u8] {
        let rec = &self.recs[id as usize];
        &self.text[rec.text as usize..(rec.text + rec.len) as usize]
    }

    /// The box `id` (`line->data` cast to `struct box *`).
    #[inline]
    pub fn get(&self, id: u32) -> BoxRef<'_> {
        let rec = &self.recs[id as usize];
        let text = &self.text[rec.text as usize..(rec.text + rec.len) as usize];
        if rec.cell & BOX_SPILLED == 0 {
            BoxRef { text, single: BoxCell { type_: LineType(rec.cell as u16), length: rec.len }, many: None }
        } else {
            let index = (rec.cell & !BOX_SPILLED) as usize;
            let count = self.cells[index].length as usize;
            BoxRef { text, single: BoxCell::default(), many: Some(&self.cells[index + 1..index + 1 + count]) }
        }
    }

    /// `box->cells`.
    #[inline]
    pub fn cell_count(&self, id: u32) -> usize {
        let rec = &self.recs[id as usize];
        if rec.cell & BOX_SPILLED == 0 {
            1
        } else {
            self.cells[(rec.cell & !BOX_SPILLED) as usize].length as usize
        }
    }

    /// Replace the cell list of box `id` (C: writes to `box->cell[]` / `box->cells`).
    /// Returns false when the store is full.
    pub fn set_cells(&mut self, id: u32, cells: &[BoxCell]) -> bool {
        let rec = self.recs[id as usize];
        if rec.cell & BOX_SPILLED != 0 {
            let index = (rec.cell & !BOX_SPILLED) as usize;
            let count = self.cells[index].length as usize;
            if cells.len() <= count && !(cells.len() == 1 && cells[0].length == rec.len) {
                /* Reuse the existing cell block. */
                self.cells[index].length = cells.len() as u32;
                self.cells[index + 1..index + 1 + cells.len()].copy_from_slice(cells);
                return true;
            }
        }
        match self.encode_cells(rec.len, cells) {
            Some(cell) => {
                self.recs[id as usize].cell = cell;
                true
            }
            None => false,
        }
    }

    /// The text part of C `append_line_format()`: the box text becomes its first
    /// `box_text_length()` bytes (sum of the cell lengths) followed by `extra`, and the last
    /// cell grows by `extra.len()`.  Returns false when the store is full or the box has no
    /// cells.
    pub fn append_text(&mut self, id: u32, extra: &[u8]) -> bool {
        let rec = self.recs[id as usize];
        let textlen = box_text_length(&self.get(id)).min(rec.len as usize);
        let newlen = textlen + extra.len();
        let old_start = rec.text as usize;
        let is_last = old_start + rec.len as usize == self.text.len();

        if self.cell_count(id) == 0 {
            return false;
        }
        if newlen > u32::MAX as usize || (!is_last && self.text.len() + newlen > u32::MAX as usize) {
            return false;
        }

        let new_start = if is_last {
            self.text.truncate(old_start + textlen);
            self.text.extend_from_slice(extra);
            old_start
        } else {
            let start = self.text.len();
            self.text.extend_from_within(old_start..old_start + textlen);
            self.text.extend_from_slice(extra);
            start
        };

        let rec = &mut self.recs[id as usize];
        rec.text = new_start as u32;
        if rec.cell & BOX_SPILLED == 0 {
            /* Single cell covering the whole text: stays that way. */
            rec.len = newlen as u32;
        } else {
            rec.len = newlen as u32;
            let index = (rec.cell & !BOX_SPILLED) as usize;
            let count = self.cells[index].length as usize;
            self.cells[index + count].length += extra.len() as u32;
        }
        true
    }
}

impl BoxStore {
    /// Zero the text of box `id` from offset `from` to its end (C: the `strncpy()` padding
    /// of a text that contains a NUL).
    pub fn zero_fill_from(&mut self, id: u32, from: usize) {
        let rec = self.recs[id as usize];
        let start = rec.text as usize + from.min(rec.len as usize);
        let end = (rec.text + rec.len) as usize;
        self.text[start..end].fill(0);
    }
}

impl Default for BoxStore {
    fn default() -> BoxStore {
        BoxStore::new()
    }
}

/*
 * Typed row storage.
 */

/// Reference to a byte string in a [`RowStore`] text arena (8 bytes, `Copy`).
/// `TextRef::default()` is the empty string.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TextRef {
    pub offset: u32,
    pub len: u32,
}

/// Per-view storage for rows of type `T` (C: the `calloc()`ed per-line data, e.g.
/// `struct commit`, `struct blame`, `struct tree_entry`) plus a byte arena for their
/// variable-length text (C: the `char text[1]` flexible member).
///
/// `view.rows::<T>()` returns the store; `Line.data` is the row index.  Rows are never freed
/// individually; `reset_view()` clears the store.  Row types must not own heap memory
/// (`String`/`Vec`): put text into the arena and keep a [`TextRef`].
pub struct RowStore<T> {
    pub rows: Vec<T>,
    pub text: Vec<u8>,
}

impl<T> RowStore<T> {
    pub const fn new() -> RowStore<T> {
        RowStore { rows: Vec::new(), text: Vec::new() }
    }

    /// Append a row; returns its index (for `Line.data`).
    #[inline]
    pub fn add(&mut self, row: T) -> u32 {
        self.rows.push(row);
        (self.rows.len() - 1) as u32
    }

    /// Copy `text` into the arena.
    #[inline]
    pub fn add_text(&mut self, text: &[u8]) -> TextRef {
        let offset = self.text.len();
        assert!(offset + text.len() <= u32::MAX as usize, "row text arena overflow");
        self.text.extend_from_slice(text);
        TextRef { offset: offset as u32, len: text.len() as u32 }
    }

    /// The bytes of `text`.
    #[inline]
    pub fn text(&self, text: TextRef) -> &[u8] {
        &self.text[text.offset as usize..(text.offset + text.len) as usize]
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Drop all rows and text (keeps the allocations).
    pub fn clear(&mut self) {
        self.rows.clear();
        self.text.clear();
    }
}

impl<T> Default for RowStore<T> {
    fn default() -> RowStore<T> {
        RowStore::new()
    }
}

impl<T> std::ops::Index<u32> for RowStore<T> {
    type Output = T;
    #[inline]
    fn index(&self, index: u32) -> &T {
        &self.rows[index as usize]
    }
}

impl<T> std::ops::IndexMut<u32> for RowStore<T> {
    #[inline]
    fn index_mut(&mut self, index: u32) -> &mut T {
        &mut self.rows[index as usize]
    }
}

/// Type-erased [`RowStore`] as kept in [`View::rows`].
pub trait AnyRows {
    fn clear(&mut self);
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: 'static> AnyRows for RowStore<T> {
    fn clear(&mut self) {
        RowStore::clear(self);
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/*
 * Lines.
 */

/// `Line.data` of a line without data (C: `line->data == NULL`, `add_line_nodata()`).
pub const NO_DATA: u32 = u32::MAX;

/// `struct line` (12 bytes; C: 16).
///
/// `data` is an index: a box id in `view.boxes` for text lines, a row index in
/// `view.rows::<T>()` for typed rows, or [`NO_DATA`].
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Line {
    pub type_: LineType,
    /// Whether the line was added by `add_wrapped_line()`, i.e. may be split over several
    /// view lines.  Unlike `wrapped` this is also set for the first and for unsplit lines.
    pub wrappable: bool,
    /// Bits 0..24: `lineno`; bits 24..32: state flags.
    bits: u32,
    /// User data
    pub data: u32,
}

const _: () = assert!(std::mem::size_of::<Line>() == 12);

const LINE_LINENO_MASK: u32 = 0x00ff_ffff;

macro_rules! line_flags {
    ($($get:ident, $set:ident = $bit:expr;)*) => {
        $(
            #[inline]
            pub fn $get(&self) -> bool {
                self.bits & (1 << $bit) != 0
            }
            #[inline]
            pub fn $set(&mut self, value: bool) {
                if value {
                    self.bits |= 1 << $bit;
                } else {
                    self.bits &= !(1 << $bit);
                }
            }
        )*
    };
}

impl Line {
    /// A zeroed line of `type_` (C: `memset(line, 0, sizeof(*line)); line->type = type`).
    #[inline]
    pub const fn new(type_: LineType, data: u32) -> Line {
        Line { type_, bits: 0, data, wrappable: false }
    }

    /// `line->lineno` (24 bits).
    #[inline]
    pub fn lineno(&self) -> u32 {
        self.bits & LINE_LINENO_MASK
    }

    /// `line->lineno = lineno` (truncated to 24 bits like the C bit field).
    #[inline]
    pub fn set_lineno(&mut self, lineno: u32) {
        self.bits = (self.bits & !LINE_LINENO_MASK) | (lineno & LINE_LINENO_MASK);
    }

    /// `line->data != NULL`.
    #[inline]
    pub fn has_data(&self) -> bool {
        self.data != NO_DATA
    }

    line_flags! {
        selected, set_selected = 24;
        dirty, set_dirty = 25;
        cleareol, set_cleareol = 26;
        wrapped, set_wrapped = 27;
        commit_title, set_commit_title = 28;
        no_commit_refs, set_no_commit_refs = 29;
        graph_indent, set_graph_indent = 30;
        search_result, set_search_result = 31;
    }
}

impl Default for Line {
    fn default() -> Line {
        Line::new(LineType(0), NO_DATA)
    }
}

/*
 * Flags.
 */

c_flags! {
    /// `enum view_flag`.
    pub struct ViewFlag(u32) {
        NO_FLAGS, VIEW_NO_FLAGS = 0;
        CUSTOM_STATUS, VIEW_CUSTOM_STATUS = 1 << 1;
        ADD_DESCRIBE_REF, VIEW_ADD_DESCRIBE_REF = 1 << 2;
        ADD_PAGER_REFS, VIEW_ADD_PAGER_REFS = 1 << 3;
        OPEN_DIFF, VIEW_OPEN_DIFF = 1 << 4;
        NO_REF, VIEW_NO_REF = 1 << 5;
        NO_GIT_DIR, VIEW_NO_GIT_DIR = 1 << 6;
        DIFF_LIKE, VIEW_DIFF_LIKE = 1 << 7;
        BLAME_LIKE, VIEW_BLAME_LIKE = 1 << 8;
        SEND_CHILD_ENTER, VIEW_SEND_CHILD_ENTER = 1 << 9;
        FILE_FILTER, VIEW_FILE_FILTER = 1 << 10;
        REV_FILTER, VIEW_REV_FILTER = 1 << 11;
        LOG_LIKE, VIEW_LOG_LIKE = 1 << 12;
        STATUS_LIKE, VIEW_STATUS_LIKE = 1 << 13;
        REFRESH, VIEW_REFRESH = 1 << 14;
        GREP_LIKE, VIEW_GREP_LIKE = 1 << 15;
        SORTABLE, VIEW_SORTABLE = 1 << 16;
        FLEX_WIDTH, VIEW_FLEX_WIDTH = 1 << 17;
        RESET_DISPLAY, VIEW_RESET_DISPLAY = 1 << 18;
        TREE_LIKE, VIEW_TREE_LIKE = 1 << 19;
    }
}

/// `view_has_flags(view, flag)`.
#[inline]
pub fn view_has_flags(view: V, flag: ViewFlag) -> bool {
    view.ops.flags.has(flag)
}

/// `view_can_refresh(view)`.
#[inline]
pub fn view_can_refresh(view: V) -> bool {
    view_has_flags(view, VIEW_REFRESH) && !view.unrefreshable
}

c_flags! {
    /// `enum open_flags`.
    pub struct OpenFlags(u32) {
        /// Use default view switching.
        DEFAULT, OPEN_DEFAULT = 0;
        /// Open in pager mode.
        STDIN, OPEN_STDIN = 1;
        /// Forward stdin to I/O process.
        FORWARD_STDIN, OPEN_FORWARD_STDIN = 2;
        /// Split current view.
        SPLIT, OPEN_SPLIT = 4;
        /// Reload view even if it is the current.
        RELOAD, OPEN_RELOAD = 8;
        /// Refresh view using previous command.
        REFRESH, OPEN_REFRESH = 16;
        /// Open already prepared command.
        PREPARED, OPEN_PREPARED = 32;
        /// Open extra data from command.
        EXTRA, OPEN_EXTRA = 64;
        /// Redirect stderr to stdin.
        WITH_STDERR, OPEN_WITH_STDERR = 128;
        PAGER_MODE, OPEN_PAGER_MODE = 1 | 2;
        ALWAYS_LOAD, OPEN_ALWAYS_LOAD = 8 | 16 | 32 | 64 | 1 | 2;
    }
}

/// `open_in_pager_mode(flags)`.
#[inline]
pub fn open_in_pager_mode(flags: OpenFlags) -> bool {
    flags.has(OPEN_PAGER_MODE)
}

/// `open_from_stdin(flags)`.
#[inline]
pub fn open_from_stdin(flags: OpenFlags) -> bool {
    flags.has(OPEN_STDIN)
}

/*
 * View structures.
 */

/// `struct position`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Position {
    /// Offset of the window top
    pub offset: usize,
    /// Offset from the window side.
    pub col: usize,
    /// Current line number
    pub lineno: usize,
}

impl Position {
    pub const fn new() -> Position {
        Position { offset: 0, col: 0, lineno: 0 }
    }
}

/// `struct sort_state`.
#[derive(Clone, Copy, Debug)]
pub struct SortState {
    /// The column sorted by (C: `struct view_column *`; null until `sort_view()` ran).
    pub current: *mut ViewColumn,
    pub reverse: bool,
}

/// `struct view_column`.
///
/// Columns form a singly linked list through raw pointers (`next`), exactly like C: the
/// list is created once by `parse_view_config()` (leaked boxes), is shared between
/// `opt().<name>_view` and `view.columns`, and nodes are never freed while reachable.
/// Iterate with [`foreach_view_column`].
#[derive(Clone, Copy, Debug)]
pub struct ViewColumn {
    pub next: *mut ViewColumn,
    pub type_: ViewColumnType,
    pub width: i32,
    pub prev_opt: ViewColumnOptions,
    pub opt: ViewColumnOptions,
    pub hidden: bool,
}

impl ViewColumn {
    /// The next column (`column->next`).
    #[inline]
    pub fn next(&self) -> Option<&'static mut ViewColumn> {
        unsafe { self.next.as_mut() }
    }
}

/// `for (column = first; column; column = column->next)`.
pub fn foreach_view_column(first: *mut ViewColumn) -> impl Iterator<Item = &'static mut ViewColumn> {
    let mut column = first;
    std::iter::from_fn(move || {
        let current = unsafe { column.as_mut() }?;
        column = current.next;
        Some(current)
    })
}

/// `struct view`.
pub struct View {
    /// View name
    pub name: &'static str,
    /// View operations
    pub ops: &'static ViewOps,
    /// Hovered commit reference (`char ref[SIZEOF_REF]`)
    pub ref_: BString,
    /// View ID. Set to id member when updating. (`char vid[SIZEOF_REF]`)
    pub vid: BString,

    /// The width and height of the main window
    pub height: i32,
    pub width: i32,
    /// The main window
    pub win: *mut WINDOW,
    /// The title window
    pub title: *mut WINDOW,

    /// What keymap does this view have
    pub keymap: Option<KeymapRef>,
    /// Sorting information.
    pub sort: SortState,

    /* Navigation */
    /// Current position.
    pub pos: Position,
    /// Previous position.
    pub prev_pos: Position,

    /// View columns rendering state
    pub columns: *mut ViewColumn,

    /* Searching */
    /// Search string (`char grep[SIZEOF_STR]`)
    pub grep: BString,
    /// Pre-compiled regexp
    pub regex: Option<Box<libc::regex_t>>,
    /// Indices of matching lines (C: `matched_line` + `matched_lines`).
    pub matched_line: Vec<u32>,

    /// If set, the view that opened this view. If this view
    /// is closed tig will switch back to the parent view.
    pub parent: Option<V>,
    pub prev: Option<V>,

    /* Buffering */
    /// Line index; C `view->lines` is `view.line.len()` / [`View::lines`].
    pub line: Vec<Line>,
    /// Text of box lines.
    pub boxes: BoxStore,
    /// Typed row store ([`V::rows`]); cleared by `reset_view()`.
    pub rows: Option<Box<dyn AnyRows>>,

    /// Number of lines with custom status, not to be counted in the view title.
    pub custom_lines: u32,
    /// What wrapped lines are split for; `None` until there is one.
    pub wrap_width: Option<WrapWidth>,
    /// Whether the view was loaded for a side-by-side diff.
    pub side_by_side: bool,

    /* Drawing */
    /// Line currently being drawn (index; only meaningful while drawing).
    pub curline: usize,
    /// Attribute currently used for drawing.
    pub curtype: LineType,
    /// Column when drawing.
    pub col: usize,
    /// Whether to force a redraw after reading.
    pub force_redraw: bool,

    /* Loading */
    /// Shell command arguments.
    pub argv: Argv,
    /// Directory from which to execute.
    pub dir: Option<BString>,
    pub io: Io,
    /// C `struct io *pipe`: true while the view is loading (`view->pipe == &view->io`).
    pub pipe: bool,
    /// Not in C: the pipe is that of the built-in history reader.
    pub has_builtin_reader: bool,
    pub start_time: libc::time_t,
    pub update_secs: libc::time_t,
    pub encoding: Option<&'static Encoding>,
    pub unrefreshable: bool,
    pub watch: Watch,

    /// Private data ([`V::private`]); created by `ops.private_new`, replaced with a fresh
    /// default value by `load_view()` (C: `memset(view->private, 0, ...)`).
    pub private: Option<Box<dyn Any>>,
}

impl View {
    /// `DEFINE_VIEW(name)`: `{ #name, &name##_ops, &argv_env }`, everything else zero.
    pub const fn new(name: &'static str, ops: &'static ViewOps) -> View {
        View {
            name,
            ops,
            ref_: Vec::new(),
            vid: Vec::new(),
            height: 0,
            width: 0,
            win: std::ptr::null_mut(),
            title: std::ptr::null_mut(),
            keymap: None,
            sort: SortState { current: std::ptr::null_mut(), reverse: false },
            pos: Position::new(),
            prev_pos: Position::new(),
            columns: std::ptr::null_mut(),
            grep: Vec::new(),
            regex: None,
            matched_line: Vec::new(),
            parent: None,
            prev: None,
            line: Vec::new(),
            boxes: BoxStore::new(),
            rows: None,
            custom_lines: 0,
            wrap_width: None,
            side_by_side: false,
            curline: 0,
            curtype: LineType(0),
            col: 0,
            force_redraw: false,
            argv: Argv::new(),
            dir: None,
            io: Io::new(),
            pipe: false,
            has_builtin_reader: false,
            start_time: 0,
            update_secs: 0,
            encoding: None,
            unrefreshable: false,
            watch: Watch::new(),
            private: None,
        }
    }

    /// `view->lines`: total number of lines.
    #[inline]
    pub fn lines(&self) -> usize {
        self.line.len()
    }

    /// `view->env` (always the global `argv_env`).
    #[inline]
    pub fn env(&self) -> &'static mut ArgvEnv {
        argv_env()
    }

    /// Drop all lines and their data: the line index, the boxes and the typed rows (the
    /// storage part of C `reset_view()`: `free(view->line[i].data); free(view->line)`).
    /// Allocations are kept for the next load.
    pub fn reset_line_data(&mut self) {
        self.line.clear();
        self.wrap_width = None;
        self.boxes.clear();
        if let Some(rows) = &mut self.rows {
            rows.clear();
        }
    }

    /// Make `view.private` a fresh default state (C: `calloc`/`memset(view->private, 0,
    /// private_size)` in `load_view()`).  No-op for views without private state.
    pub fn reset_private(&mut self) {
        self.private = self.ops.private_new.map(|new| new());
    }
}

/// `struct view *`: a `Copy` handle to one of the static views.  Never dangling.
///
/// Derefs to [`View`]; use `mut view: V` to write through it.  Two handles are equal iff
/// they refer to the same view.  References obtained through a handle must not be held
/// across calls that may touch the same view (see PORTING.md).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct V(*mut View);

impl V {
    /// Handle for a view stored in a `static Global<View>`.
    #[inline]
    pub fn from_global(view: &'static Global<View>) -> V {
        V(view.as_ptr())
    }

    /// The view as a detached `&'static mut` (same rules as `Global::get`).
    #[inline]
    #[allow(clippy::should_implement_trait)]
    pub fn get(self) -> &'static mut View {
        unsafe { &mut *self.0 }
    }

    /// `view->private` as the view's state type.  Panics if the view has no private state
    /// yet (before the first `load_view()`) or if `T` is not the type created by
    /// `ops.private_new`.
    #[inline]
    pub fn private<T: 'static>(self) -> &'static mut T {
        match self.get().private.as_mut().and_then(|private| private.downcast_mut::<T>()) {
            Some(private) => private,
            None => panic!("view {}: private state is not a {}", self.name, std::any::type_name::<T>()),
        }
    }

    /// Like [`V::private`] but `None` instead of panicking.
    #[inline]
    pub fn try_private<T: 'static>(self) -> Option<&'static mut T> {
        self.get().private.as_mut().and_then(|private| private.downcast_mut::<T>())
    }

    /// The view's typed row store (created empty on first use).  Every view uses exactly
    /// one row type `T`; panics on a mismatch.
    #[inline]
    pub fn rows<T: 'static>(self) -> &'static mut RowStore<T> {
        let view = self.get();
        let rows = view.rows.get_or_insert_with(|| Box::new(RowStore::<T>::new()));
        match rows.as_any_mut().downcast_mut::<RowStore<T>>() {
            Some(rows) => rows,
            None => panic!("view {}: rows are not {}", self.name, std::any::type_name::<T>()),
        }
    }

    /// The row of line `line` (`line->data` cast to the row type).
    #[inline]
    pub fn row<T: 'static>(self, line: usize) -> &'static mut T {
        let data = self.line[line].data;
        &mut self.rows::<T>().rows[data as usize]
    }
}

impl Deref for V {
    type Target = View;
    #[inline]
    fn deref(&self) -> &View {
        unsafe { &*self.0 }
    }
}

impl DerefMut for V {
    #[inline]
    fn deref_mut(&mut self) -> &mut View {
        unsafe { &mut *self.0 }
    }
}

impl std::fmt::Debug for V {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "V({})", self.name)
    }
}

/// `struct view_column_data`: what `ops.get_column_data` extracts from a line.
///
/// C fills in pointers into the line data.  Here references are `'static` in the detached
/// sense (valid until the view's data is modified or reset; do not store them), and small
/// values are copied (`date`, `file_size`, `line_number`, `mode`, `status`,
/// `graph_canvas`).  Use `V::get()`/`V::rows()`/`util::detach()` to produce the references.
#[derive(Clone, Copy)]
pub struct ViewColumnData {
    pub section: *mut ViewColumn,
    pub author: Option<&'static Ident>,
    pub committer: Option<&'static Ident>,
    pub commit_title: Option<&'static [u8]>,
    pub date: Option<Time>,
    pub file_name: Option<&'static [u8]>,
    pub file_size: Option<u64>,
    pub graph: Option<&'static Graph>,
    pub graph_canvas: Option<GraphCanvas>,
    pub id: Option<&'static [u8]>,
    /// The number to show, counted from 1, or 0 for a line without one; `None` for the
    /// position in the view.
    pub line_number: Option<u64>,
    pub mode: Option<libc::mode_t>,
    pub ref_: Option<&'static Ref>,
    pub refs: Option<&'static Ref>,
    /// C `const char *status`: the status character.
    pub status: Option<u8>,
    pub text: Option<&'static [u8]>,
    pub box_: Option<BoxRef<'static>>,
}

impl ViewColumnData {
    /// `struct view_column_data column_data = {0};`
    pub const fn new() -> ViewColumnData {
        ViewColumnData {
            section: std::ptr::null_mut(),
            author: None,
            committer: None,
            commit_title: None,
            date: None,
            file_name: None,
            file_size: None,
            graph: None,
            graph_canvas: None,
            id: None,
            line_number: None,
            mode: None,
            ref_: None,
            refs: None,
            status: None,
            text: None,
            box_: None,
        }
    }
}

impl Default for ViewColumnData {
    fn default() -> ViewColumnData {
        ViewColumnData::new()
    }
}

/// `view_column_bit(id)`: `view_column_bit(ViewColumnType::AUTHOR)`.
#[inline]
pub const fn view_column_bit(id: ViewColumnType) -> u64 {
    1 << (id as i32)
}

/// `view_has_column(view, id)`.
#[inline]
pub fn view_has_column(view: V, id: ViewColumnType) -> bool {
    view.ops.column_bits & view_column_bit(id) != 0
}

/// `view_column_name(id)`.
#[inline(never)]
pub fn view_column_name(id: ViewColumnType) -> BString {
    enum_name(VIEW_COLUMN_TYPE_MAP.entries[id as usize].name)
}

/// `view_ops.id`: which `argv_env` string identifies the view's content (C: `const char *id`
/// pointing at `argv_env.head`/`commit`/`blob`/`status`, or `""`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpsId {
    /// `""`
    None,
    /// `argv_env.head`
    Head,
    /// `argv_env.commit`
    Commit,
    /// `argv_env.blob`
    Blob,
    /// `argv_env.status`
    Status,
}

impl OpsId {
    /// The current value of the id string (`view->ops->id`).
    pub fn get(self) -> &'static [u8] {
        let env = argv_env();
        match self {
            OpsId::None => b"",
            OpsId::Head => &env.head,
            OpsId::Commit => &env.commit,
            OpsId::Blob => &env.blob,
            OpsId::Status => &env.status,
        }
    }
}

/// `struct view_ops`.  One `static` per view module; `None` where C has `NULL`.
pub struct ViewOps {
    /// What type of content being displayed. Used in the title bar.
    pub type_: &'static str,
    /// Points to either of ref_{head,commit,blob}
    pub id: OpsId,
    /// Flags to control the view behavior.
    pub flags: ViewFlag,
    /// Creates the zeroed private state (C: `private_size`); `None` = no private data.
    /// Use [`new_private::<State>`].
    pub private_new: Option<fn() -> Box<dyn Any>>,
    /// Open and reads in all view content.
    pub open: fn(V, OpenFlags) -> StatusCode,
    /// Read one line; updates view->line.  The buffer is the line without its terminator
    /// (see io.rs); `None` signals the end of data (C: `buf == NULL`).
    pub read: Option<fn(V, Option<&mut [u8]>, bool) -> bool>,
    /// Draw one line; `lineno` must be < view->height.  (view, line index, lineno)
    pub draw: fn(V, usize, u32) -> bool,
    /// Depending on view handle a special requests.  (view, request, line index)
    pub request: fn(V, Request, usize) -> Request,
    /// Search for regexp in a line.
    pub grep: fn(V, usize) -> bool,
    /// Select line
    pub select: fn(V, usize),
    /// Release resources when reloading the view
    pub done: Option<fn(V)>,
    /// Supported view columns.
    pub column_bits: u64,
    /// Extract line information.
    pub get_column_data: Option<fn(V, usize, &mut ViewColumnData) -> bool>,
}

/// `private_new` implementation for a state type: `private_new: Some(new_private::<MainState>)`.
pub fn new_private<T: Default + 'static>() -> Box<dyn Any> {
    Box::new(T::default())
}

/*
 * Global view state.
 */

/// C `get_view(index)`: the views in `VIEW_INFO` order, `None` past the end.
pub fn get_view(index: usize) -> Option<V> {
    Some(match index {
        0 => crate::main_view::main_view(),
        1 => crate::diff::diff_view(),
        2 => crate::log::log_view(),
        3 => crate::reflog::reflog_view(),
        4 => crate::tree::tree_view(),
        5 => crate::blob::blob_view(),
        6 => crate::blame::blame_view(),
        7 => crate::refs::refs_view(),
        8 => crate::status::status_view(),
        9 => crate::stage::stage_view(),
        10 => crate::stash::stash_view(),
        11 => crate::grep::grep_view(),
        12 => crate::pager::pager_view(),
        13 => crate::help::help_view(),
        _ => return None,
    })
}

/// Number of views.
pub const VIEW_COUNT: usize = 14;

/// `foreach_view(view, i)`: `for view in foreach_view() { ... }` (use `.enumerate()` for `i`).
pub fn foreach_view() -> impl Iterator<Item = V> {
    (0..VIEW_COUNT).filter_map(get_view)
}

/// `view_has_line(view, line)`: is `line` a valid line index.
#[inline]
pub fn view_has_line(view: V, line: usize) -> bool {
    line < view.line.len()
}

/*
 * Navigation
 */

pub fn goto_view_line(mut view: V, offset: usize, lineno: usize) -> bool {
    let mut offset = offset;
    let mut lineno = lineno;
    let lines = view.lines();
    /* C mixes `int height` into `unsigned long` arithmetic: sign-extending conversion. */
    let height = view.height as usize;

    if lineno >= lines {
        lineno = if lines > 0 { lines - 1 } else { 0 };
    }

    if offset > lineno || offset.wrapping_add(height) <= lineno {
        let half = (view.height / 2) as usize;

        if lineno > half {
            offset = lineno - half;
        } else {
            offset = 0;
        }
    }

    if offset != view.pos.offset || lineno != view.pos.lineno {
        view.pos.offset = offset;
        view.pos.lineno = lineno;
        return true;
    }

    false
}

/// Scrolling backend
pub fn do_scroll_view(mut view: V, lines: i32) {
    let mut redraw_current_line = false;
    let height = view.height as usize;

    /* The rendering expects the new offset. */
    view.pos.offset = view.pos.offset.wrapping_add(lines as usize);

    /* assert(0 <= view->pos.offset && view->pos.offset < view->lines); assert(lines); (NDEBUG) */

    /* Move current line into the view. */
    if view.pos.lineno < view.pos.offset {
        view.pos.lineno = view.pos.offset;
        redraw_current_line = true;
    } else if view.pos.lineno >= view.pos.offset.wrapping_add(height) {
        view.pos.lineno = view.pos.offset.wrapping_add(height).wrapping_sub(1);
        redraw_current_line = true;
    }

    /* Redraw the whole screen if scrolling is pointless. */
    if view.height < lines.wrapping_abs() {
        redraw_view(view);
    } else {
        let mut line = if lines > 0 { view.height - lines } else { 0 };
        let end = line + lines.wrapping_abs();

        curses::scrollok(view.win, true);
        curses::wscrl(view.win, lines);
        curses::scrollok(view.win, false);

        while line < end && draw_view_line(view, line as u32) {
            line += 1;
        }

        if redraw_current_line {
            draw_view_line(view, view.pos.lineno.wrapping_sub(view.pos.offset) as u32);
        }
        curses::wnoutrefresh(view.win);
    }

    report_clear();
}

/// Scroll frontend
pub fn scroll_view(mut view: V, request: Request) {
    let mut lines: i32 = 1;
    let height = view.height as usize;
    let nlines = view.lines();

    /* assert(view_is_displayed(view)); (NDEBUG) */

    if request == REQ_SCROLL_WHEEL_DOWN || request == REQ_SCROLL_WHEEL_UP {
        lines = opt().mouse_scroll;
    }

    match request {
        REQ_SCROLL_FIRST_COL => {
            view.pos.col = 0;
            redraw_view_from(view, 0);
            report_clear();
            return;
        }
        REQ_SCROLL_LEFT => {
            if view.pos.col == 0 {
                report!("Cannot scroll beyond the first column");
                return;
            }
            let step = apply_step(opt().horizontal_scroll, scrolled_width(view)) as usize;
            if view.pos.col <= step {
                view.pos.col = 0;
            } else {
                view.pos.col = view.pos.col.wrapping_sub(step);
            }
            redraw_view_from(view, 0);
            report_clear();
            return;
        }
        REQ_SCROLL_RIGHT => {
            let step = apply_step(opt().horizontal_scroll, scrolled_width(view)) as usize;
            view.pos.col = view.pos.col.wrapping_add(step);
            redraw_view(view);
            report_clear();
            return;
        }
        REQ_SCROLL_PAGE_DOWN | REQ_SCROLL_HALF_PAGE_DOWN | REQ_SCROLL_WHEEL_DOWN | REQ_SCROLL_LINE_DOWN => {
            if request == REQ_SCROLL_PAGE_DOWN || request == REQ_SCROLL_HALF_PAGE_DOWN {
                lines = if request == REQ_SCROLL_PAGE_DOWN { view.height } else { view.height / 2 };
            }

            if view.pos.offset.wrapping_add(lines as usize) > nlines {
                lines = nlines.wrapping_sub(view.pos.offset) as i32;
            }

            /* do not scroll past bottom ... */
            if view.pos.offset.wrapping_add(height).wrapping_add(lines as usize) > nlines {
                lines = nlines.wrapping_sub(view.pos.offset).wrapping_sub(height) as i32;
            }

            if lines == 0 || view.pos.offset.wrapping_add(height) >= nlines {
                report!("Cannot scroll beyond the last line");
                /* if wanted to move down when can no longer scroll ...
                 * move_view(view, REQ_MOVE_DOWN); */
                return;
            }
        }
        REQ_SCROLL_PAGE_UP | REQ_SCROLL_HALF_PAGE_UP | REQ_SCROLL_LINE_UP | REQ_SCROLL_WHEEL_UP => {
            if request == REQ_SCROLL_PAGE_UP || request == REQ_SCROLL_HALF_PAGE_UP {
                lines = if request == REQ_SCROLL_PAGE_UP { view.height } else { view.height / 2 };
            }

            if lines as usize > view.pos.offset {
                lines = view.pos.offset as i32;
            }

            if lines == 0 {
                report!("Cannot scroll beyond the first line");
                /* if wanted to move up when can no longer scroll ...
                 * move_view(view, REQ_MOVE_UP); */
                return;
            }

            lines = lines.wrapping_neg();
        }
        _ => die!("request %d not handled in switch", request.0),
    }

    let orig_offset = view.pos.offset;
    let orig_lineno = view.pos.lineno;

    do_scroll_view(view, lines);

    let move_lines = view.pos.offset.wrapping_sub(orig_offset).wrapping_sub(view.pos.lineno.wrapping_sub(orig_lineno)) as i32;

    let mut i = 0;
    while i < move_lines.wrapping_abs() {
        move_view(view, if move_lines < 0 { REQ_MOVE_UP } else { REQ_MOVE_DOWN });
        i += 1;
    }
}

/// Cursor moving
pub fn move_view(mut view: V, request: Request) {
    let mut scroll_steps: i32 = 0;
    let lineno = view.pos.lineno;
    let lines = view.lines();
    /* `int` operands are converted to `unsigned long` in the C expressions below. */
    let height = view.height as usize;
    let half_height = (view.height / 2) as usize;
    let mouse_scroll = opt().mouse_scroll as usize;
    let to_last = lines.wrapping_sub(lineno).wrapping_sub(1);

    let steps: i32 = match request {
        REQ_MOVE_FIRST_LINE => lineno.wrapping_neg() as i32,

        REQ_MOVE_LAST_LINE => to_last as i32,

        REQ_MOVE_PAGE_UP => (if height > lineno { lineno.wrapping_neg() } else { height.wrapping_neg() }) as i32,

        REQ_MOVE_PAGE_DOWN => (if lineno.wrapping_add(height) >= lines { to_last } else { height }) as i32,

        REQ_MOVE_HALF_PAGE_UP => (if half_height > lineno { lineno.wrapping_neg() } else { half_height.wrapping_neg() }) as i32,

        REQ_MOVE_HALF_PAGE_DOWN => (if lineno.wrapping_add(half_height) >= lines { to_last } else { half_height }) as i32,

        REQ_MOVE_WHEEL_DOWN => (if lineno.wrapping_add(mouse_scroll) >= lines { to_last } else { mouse_scroll }) as i32,

        REQ_MOVE_WHEEL_UP => (if mouse_scroll > lineno { lineno.wrapping_neg() } else { mouse_scroll.wrapping_neg() }) as i32,

        REQ_MOVE_UP | REQ_PREVIOUS => -1,

        REQ_MOVE_DOWN | REQ_NEXT => 1,

        _ => die!("request %d not handled in switch", request.0),
    };

    if steps <= 0 && view.pos.lineno == 0 {
        report!("Cannot move beyond the first line");
        return;
    } else if steps >= 0 && view.pos.lineno.wrapping_add(1) >= lines {
        report!("Cannot move beyond the last line");
        return;
    }

    /* Move the current line */
    view.pos.lineno = view.pos.lineno.wrapping_add(steps as usize);
    /* assert(0 <= view->pos.lineno && view->pos.lineno < view->lines); (NDEBUG) */

    /* Check whether the view needs to be scrolled */
    if view.pos.lineno < view.pos.offset || view.pos.lineno >= view.pos.offset.wrapping_add(height) {
        scroll_steps = steps;
        if steps < 0 && steps.wrapping_neg() as usize > view.pos.offset {
            scroll_steps = view.pos.offset.wrapping_neg() as i32;
        } else if steps > 0 {
            if view.pos.lineno == lines.wrapping_sub(1) && lines > height {
                scroll_steps = lines.wrapping_sub(view.pos.offset).wrapping_sub(1) as i32;
                if scroll_steps >= view.height {
                    scroll_steps -= view.height - 1;
                }
            }
        }
    }

    if !view_is_displayed(view) {
        view.pos.offset = view.pos.offset.wrapping_add(scroll_steps as usize);
        /* assert(0 <= view->pos.offset && view->pos.offset < view->lines); (NDEBUG) */
        (view.ops.select)(view, view.pos.lineno);
        return;
    }

    /* Repaint the old "current" line if we be scrolling */
    if steps.wrapping_abs() < view.height {
        draw_view_line(view, view.pos.lineno.wrapping_sub(steps as usize).wrapping_sub(view.pos.offset) as u32);
    }

    if scroll_steps != 0 {
        do_scroll_view(view, scroll_steps);
        return;
    }

    /* Draw the current line */
    draw_view_line(view, view.pos.lineno.wrapping_sub(view.pos.offset) as u32);

    curses::wnoutrefresh(view.win);
    report_clear();
}

pub fn select_view_line(view: V, lineno: usize) {
    select_view_line_at(view, view.pos.offset, lineno)
}

/// [`select_view_line`] with the wanted offset of the first displayed line (used as far
/// as it shows `lineno`, see [`goto_view_line`]).
pub fn select_view_line_at(view: V, offset: usize, lineno: usize) {
    let old = view.pos;

    if goto_view_line(view, offset, lineno) {
        if view_is_displayed(view) {
            if old.offset != view.pos.offset {
                redraw_view(view);
            } else {
                draw_view_line(view, old.lineno.wrapping_sub(view.pos.offset) as u32);
                draw_view_line(view, view.pos.lineno.wrapping_sub(view.pos.offset) as u32);
                curses::wnoutrefresh(view.win);
            }
        } else {
            (view.ops.select)(view, view.pos.lineno);
        }
    }
}

pub fn goto_id(view: V, expression: &[u8], from_start: bool, save_search: bool) {
    let expr = expression;
    let mut column_data = ViewColumnData::new();
    let mut id = BString::new();
    let line = view.pos.lineno;

    if view.ops.column_bits & view_column_bit(ViewColumnType::ID) == 0 {
        report!("Jumping to ID is not supported by the %s view", view.name);
        return;
    } else {
        /* snprintf(tmp, SIZEOF_STR, "%s^{}", expr) */
        let mut tmp = bformat!("%s^{}", expr);
        tmp.truncate(SIZEOF_STR - 1);
        let rev = argv_format_arg(view.env(), &tmp);
        let ok = match &rev {
            Some(rev) => {
                let rev_parse_argv = argv!["git", "rev-parse", "--revs-only", rev];
                io_run_buf(&rev_parse_argv, &mut id, SIZEOF_STR, None, true)
            }
            None => false,
        };

        if !ok {
            report!("Failed to parse expression '%s'", expr);
            return;
        }
    }

    let id = cstr(&id);

    if id.is_empty() {
        /* C passes `&view->line[view->pos.lineno]` unchecked; an empty view has no line. */
        if view_has_line(view, line)
            && get_column_data(view, line, &mut column_data)
            && column_data.id.is_some_and(string_rev_is_null)
        {
            select_view_line(view, view.pos.lineno.wrapping_add(1));
            report_clear();
        } else {
            report!("Expression '%s' is not a meaningful revision", expr);
        }
        return;
    }

    let mut line = if from_start { 0 } else { view.pos.lineno };
    let idlen = id.len();

    while view_has_line(view, line) {
        let mut column_data = ViewColumnData::new();

        if get_column_data(view, line, &mut column_data)
            && column_data.id.is_some_and(|column_id| strncasecmp(column_id, id, idlen) == 0)
        {
            if save_search {
                string_ncopy(&mut view.env().search, SIZEOF_STR, id);
            }
            select_view_line(view, line);
            report_clear();
            return;
        }
        line += 1;
    }

    report!("Unable to find commit '%s'", id);
}

/// `view->ops->get_column_data(view, line, &column_data)`; a view without the callback
/// (C: `NULL`, never called there) provides no data.
#[inline]
fn get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    match view.ops.get_column_data {
        Some(get_column_data) => get_column_data(view, line, column_data),
        None => false,
    }
}

/*
 * View history
 */

/// `struct view_state`: `data` is the view specific state (C: `void *data` of
/// `state_alloc` bytes).
#[derive(Clone, Debug)]
pub struct ViewState<T> {
    /// View position to restore
    pub position: Position,
    /// View specific state
    pub data: T,
}

/// `struct view_history`, typed by its state data (C: `{ sizeof(T) }`).  The stack top is
/// the last element.
#[derive(Debug)]
pub struct ViewHistory<T> {
    pub stack: Vec<ViewState<T>>,
    pub position: Position,
}

impl<T> ViewHistory<T> {
    pub const fn new() -> ViewHistory<T> {
        ViewHistory { stack: Vec::new(), position: Position::new() }
    }
}

impl<T> Default for ViewHistory<T> {
    fn default() -> ViewHistory<T> {
        ViewHistory::new()
    }
}

#[inline]
fn view_history_is_empty<T>(history: &ViewHistory<T>) -> bool {
    history.stack.is_empty()
}

/// C `push_view_history_state(history, position, data)`.  Nothing is pushed when `data`
/// equals the data on top of the stack.  Returns the (new or existing) top state.
/// `data` `None` (C `NULL`) pushes `T::default()` (C: zeroed).
pub fn push_view_history_state<'a, T: Clone + PartialEq + Default>(
    history: &'a mut ViewHistory<T>,
    position: &Position,
    data: Option<&T>,
) -> Option<&'a mut ViewState<T>> {
    let same = match (history.stack.last(), data) {
        (Some(state), Some(data)) => state.data == *data,
        _ => false,
    };
    if !same {
        clear_position(&mut history.position);
        history.stack.push(ViewState { position: *position, data: data.cloned().unwrap_or_default() });
    }
    history.stack.last_mut()
}

/// C `pop_view_history_state(history, position, data)`.
pub fn pop_view_history_state<T: Clone>(history: &mut ViewHistory<T>, position: Option<&mut Position>, data: Option<&mut T>) -> bool {
    if view_history_is_empty(history) {
        return false;
    }
    let Some(state) = history.stack.pop() else {
        return false;
    };

    history.position = state.position;
    if let Some(position) = position {
        *position = state.position;
    }
    if let Some(data) = data {
        *data = state.data;
    }
    true
}

/// C `reset_view_history(history)`.
pub fn reset_view_history<T: Clone>(history: &mut ViewHistory<T>) {
    while pop_view_history_state(history, None, None) {}
}

/*
 * Incremental updating
 */

#[inline]
pub fn check_position(pos: &Position) -> bool {
    pos.lineno != 0 || pos.col != 0 || pos.offset != 0
}

#[inline]
pub fn clear_position(pos: &mut Position) {
    *pos = Position::new();
}

/// C `reset_view(view)`.  Calls [`View::reset_line_data`] for the storage part.
pub fn reset_view(mut view: V) {
    /* C frees the line data first but only forgets about the lines (`view->lines = 0`)
     * at the end; the order matters for the `!view->lines` test below. */
    reset_search(view);
    view.prev_pos = view.pos;
    /* A view without a previous view is the first view */
    if view.prev.is_none() && view.lines() == 0 && view.prev_pos.lineno == 0 {
        view.prev_pos.lineno = view.env().goto_lineno as usize;
    }
    clear_position(&mut view.pos);

    if !view.columns.is_null() {
        view_column_reset(view);
    }

    view.reset_line_data();
    view.vid.clear();
    view.custom_lines = 0;
    view.update_secs = 0;
}

fn restore_view_position(mut view: V) -> bool {
    /* Ensure that the view position is in a valid state. */
    if !check_position(&view.prev_pos) || (view.pipe && view.lines() <= view.prev_pos.lineno) {
        return goto_view_line(view, view.pos.offset, view.pos.lineno);
    }

    /* Changing the view position cancels the restoring. */
    /* FIXME: Changing back to the first line is not detected. */
    if check_position(&view.pos) {
        clear_position(&mut view.prev_pos);
        return false;
    }

    if goto_view_line(view, view.prev_pos.offset, view.prev_pos.lineno) && view_is_displayed(view) {
        curses::werase(view.win);
    }

    view.pos.col = view.prev_pos.col;
    clear_position(&mut view.prev_pos);

    true
}

pub fn end_update(mut view: V, force: bool) {
    if !view.pipe {
        return;
    }
    /* A view that is loading always has a reader; without one there is nothing to wait
     * for (C would call a NULL pointer). */
    if let Some(read) = view.ops.read {
        while !read(view, None, force) {
            if !force {
                return;
            }
        }
    }
    if force {
        io_kill(&mut view.io);
    }
    io_done(&mut view.io);
    view.pipe = false;
}

fn setup_update(mut view: V, vid: &[u8]) {
    reset_view(view);
    /* XXX: Do not use string_copy_rev(), it copies until first space. */
    string_ncopy(&mut view.vid, SIZEOF_REF, vid);
    view.pipe = true;
    view.start_time = unsafe { libc::time(std::ptr::null_mut()) };
}

pub fn view_no_refresh(view: V, flags: OpenFlags) -> bool {
    let reload = flags.has(OPEN_ALWAYS_LOAD) || view.lines() == 0 || needs_other_layout(view, opened_view_width(view, flags));

    (!reload && strcmp(&view.vid, view.ops.id.get()) == 0) || (flags.has(OPEN_REFRESH) && !view_can_refresh(view))
}

/// The width that `view` is going to have once it has been opened with `flags`.
pub fn opened_view_width(view: V, flags: OpenFlags) -> i32 {
    let views = displayed_views();
    let split = (views == 1 && flags.has(OPEN_SPLIT)) || views == 2;
    let (height, mut width) = curses::getmaxyx(curses::stdscr());

    if split && vertical_split_is_enabled(opt().vertical_split, height, width) {
        let is_base_view = display()[0] == Some(view);
        let split_width = apply_vertical_split(width);

        if is_base_view {
            width -= split_width;
        } else {
            width = split_width - 1;
        }
    }

    width.max(0)
}

/// C `stat_arg(view, flags)` (C: static result buffer of 64 bytes).
fn stat_arg(view: V, flags: OpenFlags) -> BString {
    let mut opt_stat_arg = BString::new();

    string_format!(opt_stat_arg, 64, "--stat=%d", opened_view_width(view, flags));
    opt_stat_arg
}

/// Set while a view is loaded again because the built-in history reader has failed.
static LEAVE_TO_GIT: Global<bool> = Global::new(false);

struct EarlyReader {
    argv: Argv,
    io: Io,
}

static EARLY_READER: Global<Option<EarlyReader>> = Global::new(None);

/// Start the built-in history reader before there is a view to show anything, as it
/// needs a moment to ask git about the repository.  [`view_exec`] takes it over if it turns out to
/// run the same command.  This can be called again after more settings have been read.
pub fn start_builtin_reader_early<S: AsRef<[u8]>>(mut view: V, argv: &[S]) {
    let mut early = EarlyReader { argv: Argv::new(), io: Io::new() };

    if opt().history_reader != HistoryReader::BUILTIN || EARLY_READER.get().is_some() || !format_view_argv(view, argv) {
        return;
    }
    std::mem::swap(&mut early.argv, &mut view.argv);
    if history_reader::use_reader(&mut early.argv) && io_exec(&mut early.io, IO_RD, None, &commit_graph_cache_env(), &early.argv[..], 0) {
        *EARLY_READER.get() = Some(early);
    }
}

/// Whether everything was read, but the built-in history reader did not print all.
fn builtin_reader_failed(mut view: V) -> bool {
    view.has_builtin_reader && !crate::io::io_wait(&mut view.io).is_some_and(history_reader::is_final)
}

fn reload_with_git(mut view: V) {
    io_done(&mut view.io);
    view.pipe = false;

    /* The position before a refresh, if the reader has not got that far. */
    if check_position(&view.prev_pos) && !check_position(&view.pos) {
        view.pos = view.prev_pos;
    }

    *LEAVE_TO_GIT.get() = true;
    reload_view(view);
    *LEAVE_TO_GIT.get() = false;
}

pub fn view_exec(mut view: V, flags: OpenFlags) -> bool {
    let mut argv = Argv::new();

    let forward_stdin = if flags.has(OPEN_FORWARD_STDIN) { IO_RD_FORWARD_STDIN } else { 0 };
    let with_stderr = if flags.has(OPEN_WITH_STDERR) { IO_RD_WITH_STDERR } else { 0 };
    let io_flags = forward_stdin | with_stderr;

    for arg in view.argv.iter() {
        if strcmp(arg, b"--stat") != 0 {
            argv_append(&mut argv, arg);
        }
        if strcmp(arg, b"--stat") == 0 || strcmp(arg, b"--patch-with-stat") == 0 {
            argv_append(&mut argv, &stat_arg(view, flags));
        }
    }

    let is_main_view = view == crate::main_view::main_view();
    let env = if is_main_view { commit_graph_cache_env() } else { Vec::new() };
    let this = view;

    view.has_builtin_reader = is_main_view && !*LEAVE_TO_GIT.get() && io_flags == 0 && history_reader::use_reader(&mut argv);
    if let Some(mut early) = EARLY_READER.get().take() {
        if view.has_builtin_reader && argv[..] == early.argv[..] {
            view.io = early.io;
            return true;
        }
        io_kill(&mut early.io);
        io_done(&mut early.io);
    }
    io_exec(&mut view.io, IO_RD, this.dir.as_deref(), &env, &argv[..], io_flags)
}

/// Set `view.argv` to `argv` with the values of its variables.
fn format_view_argv<S: AsRef<[u8]>>(mut view: V, argv: &[S]) -> bool {
    let mut flags = 0;
    if view.prev.is_none() {
        flags |= argv_flag_first;
    }
    if !view_has_flags(view, VIEW_FILE_FILTER) || opt().file_filter {
        flags |= argv_flag_file_filter;
    }
    if !view_has_flags(view, VIEW_REV_FILTER) || opt().rev_filter {
        flags |= argv_flag_rev_filter;
    }

    let env = view.env();
    argv_format(env, &mut view.argv, argv, flags)
}

/// C `begin_update(view, dir, argv, flags)`; `argv` `None` is C `NULL` (keep `view.argv`).
pub fn begin_update<S: AsRef<[u8]>>(mut view: V, dir: Option<&[u8]>, argv: Option<&[S]>, flags: OpenFlags) -> StatusCode {
    let extra = flags.has(OPEN_EXTRA);
    let refresh = flags.has(OPEN_REFRESH | OPEN_PREPARED | OPEN_STDIN);

    if view_no_refresh(view, flags) {
        return SUCCESS;
    }

    if view.pipe {
        if extra {
            io_done(&mut view.io);
        } else {
            end_update(view, true);
        }
    }

    view.unrefreshable = open_in_pager_mode(flags);

    if let (false, Some(argv)) = (refresh, argv) {
        view.dir = dir.map(|dir| dir.to_vec());
        if !format_view_argv(view, argv) {
            return error!("Failed to format %s arguments", view.name);
        }
    }

    if !view.argv.is_null() && !view.argv.is_empty() && !view_exec(view, flags) {
        return error!("Failed to open %s view", view.name);
    }

    if open_from_stdin(flags) {
        if !io_open!(&mut view.io, "%s", "") {
            die!("Failed to open stdin");
        }
    }

    if !extra {
        setup_update(view, view.ops.id.get());
    }

    SUCCESS
}

/// `begin_update(view, NULL, NULL, flags)` (avoids naming the argv element type).
#[inline]
pub fn begin_update_prepared(view: V, flags: OpenFlags) -> StatusCode {
    begin_update::<&[u8]>(view, None, None, flags)
}

pub fn update_view(mut view: V) -> bool {
    /* Clear the view and redraw everything since the tree sorting
     * might have rearranged things. */
    let mut redraw = view.lines() == 0;
    let mut can_read = true;
    let encoding = view.encoding.or(default_encoding());

    if !view.pipe {
        return true;
    }

    if !io_can_read(&mut view.io, false) {
        if opt().show_loading && view.lines() == 0 && view_is_displayed(view) {
            let secs = unsafe { libc::time(std::ptr::null_mut()) } - view.start_time;

            if secs > 1 && secs > view.update_secs {
                if view.update_secs == 0 {
                    redraw_view(view);
                }
                update_view_title(view);
                view.update_secs = secs;
            }
        }
        return true;
    }

    /* The reader (C: view->pipe) is borrowed through a second handle: `read` gets the
     * line as a slice into the io buffer and the view itself. */
    let mut pipe = view;
    while let Some(mut line) = io_get(&mut pipe.io, b'\n', can_read) {
        if let Some(encoding) = encoding {
            match encoding_convert(encoding, line) {
                Some(converted) => line = converted,
                None => report!("Encoding failure"),
            }
        }

        let done = match view.ops.read {
            Some(read) => read(view, Some(line), false),
            None => true,
        };
        if !done {
            report!("Allocation failure");
            end_update(view, true);
            return false;
        }
        can_read = false;
    }

    if io_error(&view.io) != 0 {
        report!("Failed to read: %s", io_strerror(&view.io));
        end_update(view, true);
    } else if io_eof(&view.io) {
        if builtin_reader_failed(view) {
            reload_with_git(view);
            return true;
        }
        end_update(view, false);
    }

    /* Before the position is restored, which counts lines as they are split finally. */
    if rewrap_view(view) {
        redraw = true;
    }

    if restore_view_position(view) {
        redraw = true;
    }

    if !view_is_displayed(view) {
        return true;
    }

    if redraw && !opt().show_loading {
        curses::werase(view.win);
    }
    if redraw || view.force_redraw {
        redraw_view_from(view, 0);
    } else {
        redraw_view_dirty(view);
    }
    view.force_redraw = false;

    /* Update the title _after_ the redraw so that if the redraw picks up a
     * commit reference in view->ref it'll be available here. */
    update_view_title(view);
    reset_search(view);
    true
}

/// Scratch buffer for the title texts (`wprintw` formats into a curses-owned buffer).
static TITLE_BUF: Global<BString> = Global::new(Vec::new());

pub fn update_view_title(view: V) {
    let window = view.title;
    let update_increment: usize =
        if view_has_flags(view, VIEW_LOG_LIKE | VIEW_GREP_LIKE) { 100 } else if view_has_flags(view, VIEW_DIFF_LIKE) { 10 } else { 1 };
    let buf = TITLE_BUF.get();

    /* assert(view_is_displayed(view)); (NDEBUG) */

    if display()[current_view()] == Some(view) {
        curses::wbkgdset(window, get_view_attr(view, LINE_TITLE_FOCUS));
    } else {
        curses::wbkgdset(window, get_view_attr(view, LINE_TITLE_BLUR));
    }

    /* Each C wprintw() is one waddstr(): keep them separate calls, a write that hits the
     * end of the window does not stop the following ones from being attempted. */
    curses::werase(window);
    buf.clear();
    bwrite!(*buf, "[%s]", view.name);
    curses::mvwaddstr(window, 0, 0, buf);

    if !cstr(&view.ref_).is_empty() {
        buf.clear();
        bwrite!(*buf, " %s", &view.ref_);
        curses::waddstr(window, buf);
    }

    if !view_has_flags(view, VIEW_CUSTOM_STATUS) && !view.line.is_empty() {
        let line = view.pos.lineno;
        if view_has_line(view, line) && view.line[line].lineno() != 0 {
            let lineno = view.line[line].lineno();
            let lines = view.lines().wrapping_sub(view.custom_lines as usize);
            let total = if view.pipe { update_increment.wrapping_mul(lines / update_increment) } else { lines };

            buf.clear();
            bwrite!(*buf, " - %s %u of %zu", view.ops.type_, lineno, (lineno as usize).max(total));
            curses::waddstr(window, buf);
        }
    }

    if view.pipe {
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        let secs = unsafe { libc::difftime(now, view.start_time) } as i64;

        /* Three git seconds are a long time ... */
        if secs > 2 {
            buf.clear();
            bwrite!(*buf, " loading %llds", secs);
            curses::waddstr(window, buf);
        }
    }

    let view_lines = view.pos.offset.wrapping_add(view.height as usize) as u32;
    let lines: u32 = if view.lines() != 0 { ((view_lines as usize).min(view.lines()).wrapping_mul(100) / view.lines()) as u32 } else { 0 };
    buf.clear();
    bwrite!(*buf, " %u%%", lines);
    curses::mvwaddstr(window, 0, view.width - count_digits(lines as u64) - 2, buf);

    if display()[current_view()] == Some(view) {
        crate::display::update_terminal_title(view.name);
    }

    curses::wnoutrefresh(window);
}

/*
 * View opening
 */

#[inline(never)]
pub fn split_view(mut prev: V, mut view: V) {
    let nviews = displayed_views();
    let (height, width) = curses::getmaxyx(curses::stdscr());
    let vsplit = vertical_split_is_enabled(opt().vertical_split, height, width);

    display()[1] = Some(view);
    set_current_view(if opt().focus_child { 1 } else { 0 });
    *crate::display::CURRENT_VIEW_FOCUSED_BY_USER.get() = false;
    view.parent = Some(prev);
    resize_display();

    if prev.pos.lineno.wrapping_sub(prev.pos.offset) >= prev.height as usize {
        /* Take the title line into account. */
        let lines = prev.pos.lineno.wrapping_sub(prev.pos.offset).wrapping_sub(prev.height as usize).wrapping_add(1) as i32;

        /* Scroll the view that was split if the current line is
         * outside the new limited view. */
        do_scroll_view(prev, lines);
    }

    if view != prev && view_is_displayed(prev) {
        /* "Blur" the previous view. */
        update_view_title(prev);
        draw_view_line(prev, prev.pos.lineno.wrapping_sub(prev.pos.offset) as u32);
        curses::wnoutrefresh(prev.win);
    }

    if view_has_flags(prev, VIEW_FLEX_WIDTH) && vsplit && nviews == 1 {
        reload_view(prev);
    }
}

pub fn maximize_view(view: V, redraw: bool) {
    let nviews = displayed_views();
    let (height, width) = curses::getmaxyx(curses::stdscr());
    let vsplit = vertical_split_is_enabled(opt().vertical_split, height, width);

    *display() = [None, None];
    set_current_view(0);
    *crate::display::CURRENT_VIEW_FOCUSED_BY_USER.get() = false;
    display()[current_view()] = Some(view);
    resize_display();
    if redraw {
        redraw_display(false);
        report_clear();
    }

    if view_has_flags(view, VIEW_FLEX_WIDTH) && vsplit && nviews > 1 {
        reload_view(view);
    }
}

pub fn load_view(mut view: V, prev: Option<V>, flags: OpenFlags) {
    let mut flags = flags;
    let mut refresh = !view_no_refresh(view, flags);

    /* When prev == view it means this is the first loaded view. */
    if let Some(prev) = prev {
        if view != prev {
            view.prev = Some(prev);
        }
    }

    if !refresh && view_can_refresh(view) {
        let changed = watch_update_single(&mut view.watch, WATCH_EVENT_SWITCH_VIEW);

        if !changed.is_empty() {
            if changed.has(WATCH_REFS) {
                load_refs(true);
            }

            refresh = watch_dirty(&mut view.watch);
            if refresh {
                flags |= OPEN_REFRESH;
            }
        }
    }

    if refresh {
        if view.pipe {
            end_update(view, true);
        }
        if view.ops.private_new.is_some() {
            if view.private.is_none() {
                view.reset_private();
            } else {
                if let Some(done) = view.ops.done {
                    done(view);
                }
                view.reset_private();
            }
        }

        let code = (view.ops.open)(view, flags);
        if code != SUCCESS {
            report!("%s", get_status_message(code));
            return;
        }
    }

    if let Some(prev) = prev {
        let split = flags.has(OPEN_SPLIT);

        if split {
            split_view(prev, view);
        } else {
            maximize_view(view, false);
        }
    }

    restore_view_position(view);

    if view.pipe && view.lines() == 0 {
        /* Clear the old view and let the incremental updating refill
         * the screen. */
        if opt().show_loading {
            curses::werase(view.win);
        }
        /* Do not clear the position if it is the first view. */
        if view.prev.is_some() && !flags.has(OPEN_RELOAD | OPEN_REFRESH) {
            clear_position(&mut view.prev_pos);
            report_clear();
        }
    } else if view_is_displayed(view) {
        redraw_view(view);
        report_clear();
    }
}

/// `refresh_view(view)`.
#[inline]
pub fn refresh_view(view: V) {
    load_view(view, None, OPEN_REFRESH)
}

/// `reload_view(view)`.
#[inline]
pub fn reload_view(view: V) {
    load_view(view, None, OPEN_RELOAD)
}

pub fn open_view(prev: Option<V>, mut view: V, flags: OpenFlags) {
    let mut prev = prev;
    let reload = flags.has(OPEN_RELOAD | OPEN_PREPARED);
    let nviews = displayed_views();

    /* assert(flags ^ OPEN_REFRESH); (NDEBUG) */

    if Some(view) == prev && nviews == 1 && !reload {
        if view.parent.is_some() {
            view.parent = None;
        } else {
            report!("Already in %s view", view.name);
        }
        return;
    }

    if !view_has_flags(view, VIEW_NO_GIT_DIR) && cstr(&repo().git_dir).is_empty() {
        report!("The %s view is disabled in pager mode", view.name);
        return;
    }

    /* don't use a child view as previous view */
    if let Some(p) = prev {
        if p.parent.is_some() && Some(p) == display()[1] {
            prev = p.parent;
        }
    }

    if Some(view) != display()[0] {
        view.parent = None;
    }

    if view.keymap.is_none() {
        view.keymap = get_keymap(view.name.as_bytes());
    }
    load_view(view, Some(prev.unwrap_or(view)), flags);
}

pub fn open_argv<S: AsRef<[u8]>>(prev: Option<V>, mut view: V, argv: &[S], dir: Option<&[u8]>, flags: OpenFlags) {
    if view.pipe {
        end_update(view, true);
    }
    let dir = dir.map(|dir| dir.to_vec());
    view.dir = dir;

    if !argv_copy(&mut view.argv, argv) {
        report!("Failed to open %s view: %s", view.name, io_strerror(&view.io));
    } else {
        open_view(prev, view, flags | OPEN_PREPARED);
    }
}

/*
 * Various utilities.
 */

/// `get_sort_field(view)`: `view->sort.current->type`.
#[inline]
pub fn get_sort_field(view: V) -> ViewColumnType {
    unsafe { (*view.sort.current).type_ }
}

/// C `apply_comparator(cmp, o1, o2)`.
#[inline]
fn apply_comparator<T>(cmp: impl FnOnce(T, T) -> i32, o1: Option<T>, o2: Option<T>) -> i32 {
    match (o1, o2) {
        (Some(o1), Some(o2)) => cmp(o1, o2),
        (o1, o2) => o2.is_some() as i32 - o1.is_some() as i32,
    }
}

/// C `number_compare(size1, size2)` on `unsigned long`: the difference truncated to `int`.
#[inline]
fn number_compare(size1: u64, size2: u64) -> i32 {
    size1.wrapping_sub(size2) as i32
}

/// C `mode_is_dir(mode)`.
#[inline]
fn mode_is_dir(mode: Option<libc::mode_t>) -> bool {
    mode.is_some_and(|mode| mode & libc::S_IFMT == libc::S_IFDIR)
}

/// `column_data->section->opt.section.text` (C dereferences the section unchecked).
#[inline]
fn section_text(column_data: &ViewColumnData) -> Option<&'static [u8]> {
    unsafe { column_data.section.as_ref() }.and_then(|section| section.opt.section.text)
}

fn compare_view_column(
    column: ViewColumnType,
    use_file_mode: bool,
    line1: &Line,
    column_data1: &ViewColumnData,
    line2: &Line,
    column_data2: &ViewColumnData,
) -> i32 {
    match column {
        ViewColumnType::AUTHOR => {
            apply_comparator(|a, b| ident_compare(Some(a), Some(b)), column_data1.author, column_data2.author)
        }

        ViewColumnType::COMMITTER => {
            apply_comparator(|a, b| ident_compare(Some(a), Some(b)), column_data1.committer, column_data2.committer)
        }

        ViewColumnType::DATE => apply_comparator(timecmp, column_data1.date.as_ref(), column_data2.date.as_ref()),

        ViewColumnType::ID => apply_comparator(strcmp, column_data1.id, column_data2.id),

        ViewColumnType::FILE_NAME => {
            if use_file_mode && mode_is_dir(column_data1.mode) != mode_is_dir(column_data2.mode) {
                return if mode_is_dir(column_data1.mode) { -1 } else { 1 };
            }
            apply_comparator(strcmp, column_data1.file_name, column_data2.file_name)
        }

        ViewColumnType::FILE_SIZE => apply_comparator(number_compare, column_data1.file_size, column_data2.file_size),

        ViewColumnType::LINE_NUMBER => line1.lineno() as i32 - line2.lineno() as i32,

        ViewColumnType::MODE => {
            /* As `int`, like in C: `mode_t` has only 16 bits on macOS. */
            apply_comparator(|a: libc::mode_t, b: libc::mode_t| (a as i32).wrapping_sub(b as i32), column_data1.mode, column_data2.mode)
        }

        ViewColumnType::REF => apply_comparator(ref_compare, column_data1.ref_, column_data2.ref_),

        ViewColumnType::COMMIT_TITLE => apply_comparator(strcmp, column_data1.commit_title, column_data2.commit_title),

        ViewColumnType::SECTION => apply_comparator(strcmp, section_text(column_data1), section_text(column_data2)),

        ViewColumnType::STATUS => {
            /* `*status1 - *status2` on (signed) chars. */
            apply_comparator(|a: u8, b: u8| a as i8 as i32 - b as i8 as i32, column_data1.status, column_data2.status)
        }

        ViewColumnType::TEXT => {
            if let (Some(box1), Some(box2)) = (&column_data1.box_, &column_data2.box_) {
                return strcmp(box1.text, box2.text);
            }
            apply_comparator(strcmp, column_data1.text, column_data2.text)
        }
    }
}

static VIEW_COLUMN_ORDER: [ViewColumnType; 13] = [
    ViewColumnType::FILE_NAME,
    ViewColumnType::STATUS,
    ViewColumnType::MODE,
    ViewColumnType::FILE_SIZE,
    ViewColumnType::DATE,
    ViewColumnType::AUTHOR,
    ViewColumnType::COMMITTER,
    ViewColumnType::COMMIT_TITLE,
    ViewColumnType::LINE_NUMBER,
    ViewColumnType::SECTION,
    ViewColumnType::TEXT,
    ViewColumnType::REF,
    ViewColumnType::ID,
];

/// C `sort_view_compare(l1, l2)` for the lines at index `l1` and `l2` of the sorting view
/// (C: the static `sorting_view`).
fn sort_view_compare(sorting_view: V, l1: usize, l2: usize) -> i32 {
    let mut column_data1 = ViewColumnData::new();
    let mut column_data2 = ViewColumnData::new();
    let reverse = sorting_view.sort.reverse;
    let column = get_sort_field(sorting_view);

    if !get_column_data(sorting_view, l1, &mut column_data1) {
        return -1;
    } else if !get_column_data(sorting_view, l2, &mut column_data2) {
        return 1;
    }

    let line1 = sorting_view.line[l1];
    let line2 = sorting_view.line[l2];
    let mut cmp = compare_view_column(column, true, &line1, &column_data1, &line2, &column_data2);

    /* Ensure stable sorting by ordering by the other
     * columns if the selected column values are equal. */
    let mut i = 0;
    while cmp == 0 && i < VIEW_COLUMN_ORDER.len() {
        if column != VIEW_COLUMN_ORDER[i] {
            cmp = compare_view_column(VIEW_COLUMN_ORDER[i], false, &line1, &column_data1, &line2, &column_data2);
        }
        i += 1;
    }

    if reverse {
        cmp.wrapping_neg()
    } else {
        cmp
    }
}

/// glibc's `qsort()` is a top-down merge sort (`msort_with_tmp()`); this is the same
/// algorithm with the same sequence of comparisons, so the result is identical even for
/// the cases where `sort_view_compare()` is not a consistent ordering (lines without
/// column data).  While two runs are merged both still live in `view.line`, which is what
/// lets the comparator work on line indices.
fn msort_with_tmp(mut view: V, tmp: &mut Vec<Line>, b: usize, n: usize) {
    if n <= 1 {
        return;
    }

    let mut n1 = n / 2;
    let mut n2 = n - n1;
    let mut b1 = b;
    let mut b2 = b + n1;

    msort_with_tmp(view, tmp, b1, n1);
    msort_with_tmp(view, tmp, b2, n2);

    tmp.clear();
    while n1 > 0 && n2 > 0 {
        if sort_view_compare(view, b1, b2) <= 0 {
            tmp.push(view.line[b1]);
            b1 += 1;
            n1 -= 1;
        } else {
            tmp.push(view.line[b2]);
            b2 += 1;
            n2 -= 1;
        }
    }

    if n1 > 0 {
        tmp.extend_from_slice(&view.line[b1..b1 + n1]);
    }
    view.line[b..b + (n - n2)].copy_from_slice(&tmp[..n - n2]);
}

pub fn resort_view(mut view: V, renumber: bool) {
    let mut tmp = Vec::with_capacity(view.lines());
    msort_with_tmp(view, &mut tmp, 0, view.lines());

    if renumber {
        let mut lineno = 1;

        for line in view.line.iter_mut() {
            if line.lineno() != 0 {
                line.set_lineno(lineno);
                lineno += 1;
            }
        }
    }
}

pub fn sort_view(mut view: V, change_field: bool) {
    if change_field {
        loop {
            let next = unsafe { (*view.sort.current).next };
            view.sort.current = if !next.is_null() { next } else { view.columns };
            if get_sort_field(view) == ViewColumnType::ID && !unsafe { (*view.sort.current).opt.id.display } {
                continue;
            }
            break;
        }
    } else {
        view.sort.reverse = !view.sort.reverse;
    }

    resort_view(view, false);
}

/// C `view_column_text(view, column_data, column)`.  The result is the raw byte string;
/// C string semantics (text up to the first NUL) are applied by the callers.
fn view_column_text(view: V, column_data: &ViewColumnData, column: &ViewColumn) -> &'static [u8] {
    let mut text: Option<&'static [u8]> = Some(b"");

    match column.type_ {
        ViewColumnType::AUTHOR => {
            if column_data.author.is_some() {
                text = Some(mkauthor(column_data.author, column.opt.author.width, column.opt.author.display));
            }
        }

        ViewColumnType::COMMITTER => {
            if column_data.committer.is_some() {
                text = Some(mkauthor(column_data.committer, column.opt.committer.width, column.opt.committer.display));
            }
        }

        ViewColumnType::COMMIT_TITLE => text = column_data.commit_title,

        ViewColumnType::DATE => {
            if let Some(date) = &column_data.date {
                text = Some(mkdate(Some(date), column.opt.date.display, column.opt.date.local, column.opt.date.format));
            }
        }

        ViewColumnType::REF => {
            if let Some(ref_) = column_data.ref_ {
                text = Some(ref_.name());
            }
        }

        ViewColumnType::FILE_NAME => {
            if let Some(file_name) = column_data.file_name {
                text = Some(file_name);
            }
        }

        ViewColumnType::FILE_SIZE => {
            if let Some(file_size) = column_data.file_size {
                text = Some(mkfilesize(file_size, column.opt.file_size.display));
            }
        }

        ViewColumnType::ID => {
            if column.opt.id.display {
                text = column_data.id;
            }
        }

        ViewColumnType::LINE_NUMBER => {}

        ViewColumnType::MODE => {
            if let Some(mode) = column_data.mode {
                text = Some(mkmode(mode).as_bytes());
            }
        }

        ViewColumnType::STATUS => {
            if let Some(status) = column_data.status {
                text = Some(mkstatus(status, column.opt.status.display));
            }
        }

        ViewColumnType::SECTION => text = section_text(column_data),

        ViewColumnType::TEXT => text = column_data.text,
    }

    text.unwrap_or(b"")
}

fn grep_refs(view: V, column: &ViewColumn, ref_: Option<&'static Ref>) -> bool {
    /* C: regexec(view->regex, ref->name, ...) for each ref of the list. */
    let mut ref_ = ref_;
    while let Some(r) = ref_ {
        if grep_text(view, &[r.name()]) {
            return true;
        }
        ref_ = r.next();
    }

    false
}

/// The generic `ops.grep`.
pub fn view_column_grep(view: V, line: usize) -> bool {
    let mut column_data = ViewColumnData::new();
    let ok = get_column_data(view, line, &mut column_data);

    if !ok {
        return false;
    }

    if !column_data.section.is_null() {
        return match section_text(&column_data) {
            Some(text) => grep_text(view, &[text]),
            None => grep_text(view, &[]),
        };
    }

    for column in foreach_view_column(view.columns) {
        let text = view_column_text(view, &column_data, column);

        if grep_text(view, &[text]) {
            return true;
        }

        if column.type_ == ViewColumnType::COMMIT_TITLE && column.opt.commit_title.refs && grep_refs(view, column, column_data.refs) {
            return true;
        }
    }

    false
}

pub fn view_column_info_changed(view: V, update: bool) -> bool {
    let mut changed = false;

    for column in foreach_view_column(view.columns) {
        if column.prev_opt != column.opt {
            if !update {
                return true;
            }
            column.prev_opt = column.opt;
            changed = true;
        }
    }

    changed
}

pub fn view_column_reset(view: V) {
    view_column_info_changed(view, true);
    for column in foreach_view_column(view.columns) {
        column.width = 0;
    }
}

/// C `parse_view_column_config_expr(&pos, &name, &value, first)` on the NUL terminated
/// buffer `buf`.  Returns the name and value as ranges of `buf`; `None` stands for the C
/// literals `"display"` (name) and `"yes"` (value).
fn parse_view_column_config_expr(
    buf: &mut [u8],
    pos: &mut usize,
    first: bool,
) -> (Option<std::ops::Range<usize>>, Option<std::ops::Range<usize>>) {
    let start = *pos;
    let strlen = cstr(&buf[start..]).len();
    let len = buf[start..start + strlen].iter().position(|&c| c == b',').unwrap_or(strlen);

    if strlen > len {
        buf[start + len] = 0;
    }
    let optlen = buf[start..start + len].iter().position(|&c| c == b':' || c == b'=').unwrap_or(len);

    if first {
        if optlen == len {
            let value = if len != 0 { Some(start..start + len) } else { None };
            *pos += len + 1;
            return (None, value);
        }

        /* Fake boolean enum value. */
        return (None, None);
    }

    let name = start..start + optlen;
    let value = if optlen == len { None } else { Some(start + optlen + 1..start + len) };
    buf[start + optlen] = 0;
    *pos += len + 1;

    (Some(name), value)
}

fn parse_view_column_option(column: &mut ViewColumn, opt_name: &[u8], opt_value: &[u8]) -> StatusCode {
    let type_ = column.type_;
    let (name, mut info) = column_option_info(type_, &mut column.opt);

    match find_option_info(&mut info, b"", opt_name) {
        Some(option) => parse_option(option, name.as_bytes(), opt_value),
        None => error!("Unknown option `%s' for column %s", opt_name, view_column_name(type_)),
    }
}

fn parse_view_column_config_exprs(column: &mut ViewColumn, arg: &[u8]) -> StatusCode {
    let mut buf = BString::new();
    let mut first = true;
    let mut code = SUCCESS;

    string_ncopy(&mut buf, SIZEOF_STR, arg);
    let end = buf.len();
    buf.push(0);

    let mut pos = 0;
    while code == SUCCESS && pos <= end {
        let (name, value) = parse_view_column_config_expr(&mut buf, &mut pos, first);
        let name: &[u8] = match name {
            Some(name) => &buf[name],
            None => b"display",
        };
        let value: &[u8] = match value {
            Some(value) => &buf[value],
            None => b"yes",
        };

        code = parse_view_column_option(column, name, value);
        first = false;
    }

    code
}

/// C `parse_view_column_type(column, &arg)`.
fn parse_view_column_type(column: &mut ViewColumn, arg: &mut &[u8]) -> StatusCode {
    let typelen = arg.iter().position(|&c| c == b':' || c == b',').unwrap_or(arg.len());

    for (type_, entry) in VIEW_COLUMN_TYPE_MAP.entries.iter().enumerate() {
        if enum_equals(entry.name.as_bytes(), &arg[..typelen]) {
            *arg = &arg[typelen + (typelen < arg.len()) as usize..];
            column.type_ = ViewColumnType::from_i32(type_ as i32);
            return SUCCESS;
        }
    }

    error!("Failed to parse view column type: %.*s", typelen as i32, *arg)
}

fn find_view(view_name: &[u8]) -> Option<V> {
    foreach_view().find(|view| strncmp(view_name, view.name.as_bytes(), view.name.len()) == 0)
}

/// C `parse_view_column_config(view_name, type, option_name, argv)`; `option_name` may be
/// `None` (C `NULL`: `argv` holds `name:value` expressions).
pub fn parse_view_column_config<S: AsRef<[u8]>>(view_name: &[u8], type_: ViewColumnType, option_name: Option<&[u8]>, argv: &[S]) -> StatusCode {
    let Some(view) = find_view(view_name) else {
        return error!("Unknown view: %s", view_name);
    };

    if view.ops.column_bits & view_column_bit(type_) == 0 {
        return error!("The %s view does not support %s column", view.name, view_column_name(type_));
    }

    let Some(column) = get_view_column(view, type_) else {
        return error!("The %s view does not have a %s column configured", view.name, view_column_name(type_));
    };

    let arg: &[u8] = argv.first().map_or(b"" as &[u8], |arg| cstr(arg.as_ref()));
    if let Some(option_name) = option_name {
        return parse_view_column_option(column, option_name, arg);
    }
    parse_view_column_config_exprs(column, arg)
}

/// The column arrays allocated by [`parse_view_config`] that are still in use, as
/// `(address, columns)`: what is needed to `free(view->columns)`.
static VIEW_COLUMN_ARRAYS: Global<Vec<(usize, usize)>> = Global::new(Vec::new());

fn free_view_columns(columns: *mut ViewColumn) {
    let arrays = VIEW_COLUMN_ARRAYS.get();

    if let Some(index) = arrays.iter().position(|&(address, _)| address == columns as usize) {
        let (_, size) = arrays.swap_remove(index);
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(columns, size)) });
    }
}

/// C `parse_view_config(&column, view_name, argv)`: (re)build the column list for the
/// `<view_name>-view` option; `column` is the option variable (`&mut opt().main_view`).
pub fn parse_view_config<S: AsRef<[u8]>>(column_ref: &mut *mut ViewColumn, view_name: &[u8], argv: &[S]) -> StatusCode {
    let mut code = SUCCESS;
    let size = argv_size(argv);
    let Some(mut view) = find_view(view_name) else {
        return error!("Unknown view: %s", view_name);
    };

    /* columns = calloc(size, sizeof(*columns)) */
    let zeroed = ViewColumn {
        next: std::ptr::null_mut(),
        type_: ViewColumnType::from_i32(0),
        width: 0,
        prev_opt: ViewColumnOptions::default(),
        opt: ViewColumnOptions::default(),
        hidden: false,
    };
    let columns: *mut ViewColumn =
        if size > 0 { Box::into_raw(vec![zeroed; size].into_boxed_slice()) as *mut ViewColumn } else { std::ptr::null_mut() };
    if !columns.is_null() {
        VIEW_COLUMN_ARRAYS.get().push((columns as usize, size));
    }

    let mut column: *mut ViewColumn = std::ptr::null_mut();
    let mut i = 0;
    while code == SUCCESS && i < size {
        let mut arg: &[u8] = cstr(argv[i].as_ref());

        if !column.is_null() {
            unsafe { (*column).next = columns.add(i) };
        }
        column = unsafe { columns.add(i) };
        let column = unsafe { &mut *column };

        code = parse_view_column_type(column, &mut arg);
        if code != SUCCESS {
            break;
        }

        if view.ops.column_bits & view_column_bit(column.type_) == 0 {
            /* (C leaks the array here.) */
            let code = error!("The %s view does not support %s column", view.name, view_column_name(column.type_));
            free_view_columns(columns);
            return code;
        }

        if (column.type_ == ViewColumnType::TEXT || column.type_ == ViewColumnType::COMMIT_TITLE) && i + 1 < size {
            let code = error!("The %s column must always be last", view_column_name(column.type_));
            free_view_columns(columns);
            return code;
        }

        code = parse_view_column_config_exprs(column, arg);
        column.prev_opt = column.opt;
        i += 1;
    }

    if code == SUCCESS {
        free_view_columns(view.columns);
        view.columns = columns;
        view.sort.current = view.columns;
        *column_ref = columns;
    } else {
        free_view_columns(columns);
    }

    code
}

fn format_view_column_options(options: &[OptionInfo], buf: &mut BString, bufsize: usize) -> StatusCode {
    let mut name = BString::new();
    let mut bufpos = 0;
    let mut sep = ":";

    buf.clear();

    for option in options {
        let mut assign = "=";

        if !enum_name_copy(&mut name, SIZEOF_STR, option.name.as_bytes()) {
            return error!("No space left in buffer");
        }
        let Some(mut value) = format_option_value(option, SIZEOF_STR) else {
            return error!("No space left in buffer");
        };
        /* C only checks the return value for NULL and then reads its own `value` buffer:
         * for an unset string option format_option_value() returns the literal "\"\""
         * without touching the buffer, so the column option is saved as `format=`. */
        if let crate::options::OptionValue::Str(opt) = option.value {
            if unsafe { (*opt).is_none() } {
                value.clear();
            }
        }

        if strcmp(&name, b"display") == 0 {
            name.clear();
            assign = "";
        }

        if option.type_ == "bool" && strcmp(&value, b"yes") == 0 {
            if name.is_empty() {
                sep = ":yes,";
                continue;
            }

            /* For non-display boolean options 'yes' is implied. */
        }

        if option.type_ == "int" && strcmp(&value, b"0") == 0 {
            continue;
        }

        if !string_format_from!(*buf, bufsize, &mut bufpos, "%s%s%s%s", sep, &name, assign, &value) {
            return error!("No space left in buffer");
        }

        sep = ",";
    }

    SUCCESS
}

fn format_view_column(column: &mut ViewColumn, buf: &mut BString, bufsize: usize) -> StatusCode {
    let (_, info) = column_option_info(column.type_, &mut column.opt);

    format_view_column_options(&info, buf, bufsize)
}

/// C `format_view_config(column, buf, bufsize)`.
pub fn format_view_config(column: *mut ViewColumn, buf: &mut BString, bufsize: usize) -> StatusCode {
    let map = &VIEW_COLUMN_TYPE_MAP;
    let mut sep = "";
    let mut bufpos = 0;
    let mut type_ = BString::new();
    let mut value = BString::new();

    for column in foreach_view_column(column) {
        let code = format_view_column(column, &mut value, SIZEOF_STR);

        if code != SUCCESS {
            return code;
        }

        if !enum_name_copy(&mut type_, SIZEOF_STR, map.entries[column.type_ as usize].name.as_bytes())
            || !string_format_from!(*buf, bufsize, &mut bufpos, "%s%s%s", sep, &type_, &value)
        {
            return error!("No space left in buffer");
        }

        sep = " ";
    }

    SUCCESS
}

pub fn get_view_column(view: V, type_: ViewColumnType) -> Option<&'static mut ViewColumn> {
    foreach_view_column(view.columns).find(|column| column.type_ == type_)
}

/// C `MAXWIDTH(maxwidth)`.
#[inline]
fn maxwidth(view: V, width: i32, maxwidth: i32) -> i32 {
    if width == 0 {
        if maxwidth < 0 {
            maxwidth.wrapping_neg().wrapping_mul(view.width) / 100
        } else {
            maxwidth
        }
    } else {
        0
    }
}

/// The display width of a `date` column text that is known without formatting it: the
/// default formats (`%Y-%m-%d %H:%M` plus a five character time zone unless shown in local
/// time) have a fixed width for any four digit year.  `None` when `mkdate()` has to tell.
#[inline]
fn fixed_date_width(date: &Time, display: Date, local: bool) -> Option<i32> {
    /* 250e9: a bit before the year 9999, with room for any time zone offset. */
    if display == Date::DEFAULT && date.sec > 0 && date.sec < 250_000_000_000 {
        Some(if local { 16 } else { 22 })
    } else {
        None
    }
}

pub fn view_column_info_update(mut view: V, line: usize) -> bool {
    let mut column_data = ViewColumnData::new();
    let mut changed = false;

    if !get_column_data(view, line, &mut column_data) {
        return false;
    }

    for column in foreach_view_column(view.columns) {
        let mut width = 0;
        let mut maxwidth_ = 0;

        match column.type_ {
            ViewColumnType::AUTHOR => {
                width = column.opt.author.width;
                maxwidth_ = maxwidth(view, width, column.opt.author.maxwidth);
            }

            ViewColumnType::COMMITTER => {
                width = column.opt.committer.width;
                maxwidth_ = maxwidth(view, width, column.opt.committer.maxwidth);
            }

            ViewColumnType::COMMIT_TITLE => {}

            ViewColumnType::DATE => width = column.opt.date.width,

            ViewColumnType::FILE_NAME => {
                width = column.opt.file_name.width;
                maxwidth_ = maxwidth(view, width, column.opt.file_name.maxwidth);
            }

            ViewColumnType::FILE_SIZE => width = column.opt.file_size.width,

            ViewColumnType::ID => {
                width = column.opt.id.width;
                if width == 0 {
                    width = opt().id_width;
                }
                if width == 0 {
                    width = 7;
                }
            }

            ViewColumnType::LINE_NUMBER => {
                width = column.opt.line_number.width;
                if width == 0 {
                    width = match column_data.line_number {
                        Some(line_number) => count_digits(line_number),
                        None => count_digits(view.lines() as u64),
                    };
                }
                if width < 3 {
                    width = 3;
                }
            }

            ViewColumnType::MODE => width = column.opt.mode.width,

            ViewColumnType::REF => {
                width = column.opt.ref_.width;
                maxwidth_ = maxwidth(view, width, column.opt.ref_.maxwidth);
            }

            ViewColumnType::SECTION => {}

            ViewColumnType::STATUS => {}

            ViewColumnType::TEXT => {}
        }

        /* C: `if (*text && !width) width = utf8_width(text);` with the text computed up
         * front for every column.  The text is only needed here, so it is only produced
         * here; and since a character is never wider than its encoding is long, a text
         * that has no more bytes than the column is wide cannot widen the column. */
        if width == 0 {
            let known = match (column.type_, &column_data.date) {
                (ViewColumnType::DATE, Some(date)) => fixed_date_width(date, column.opt.date.display, column.opt.date.local),
                _ => None,
            };

            match known {
                Some(known) => width = known,
                None => {
                    let text = view_column_text(view, &column_data, column);

                    if text.len() as u64 > column.width.max(0) as u64 {
                        width = utf8_width(cstr(text));
                    }
                }
            }
        }

        if maxwidth_ > 0 && width > maxwidth_ {
            width = maxwidth_;
        }

        if width > column.width {
            column.width = width;
            changed = true;
        }
    }

    if changed {
        view.force_redraw = true;
    }
    changed
}

/// Make the line number column wide enough for `lineno`.
pub fn fit_line_number_column(mut view: V, lineno: u32) {
    let digits = count_digits(lineno as u64);

    for column in foreach_view_column(view.columns) {
        if column.type_ == ViewColumnType::LINE_NUMBER && column.opt.line_number.width == 0 && column.width < digits {
            column.width = digits;
            view.force_redraw = true;
        }
    }
}

/// Declared in `view.h` but not defined (nor used) upstream: whether any line of the view
/// is a wrapped continuation line.
pub fn view_has_wrapped_lines(view: V) -> bool {
    view.line.iter().any(|line| line.wrapped())
}

/// C `find_line_by_type(view, line, type, direction, fence)`: starting at line index `line`
/// and stepping by `direction`, the first line of `type_`; `None` when the view ends or a
/// line of type `fence` is hit first.  `line` may be out of range (e.g. `line + 1` past the
/// end, or `line.wrapping_sub(1)` at the top): the result is then `None`, as in C.
pub fn find_line_by_type(view: V, line: usize, type_: LineType, direction: i32, fence: LineType) -> Option<usize> {
    let mut line = line;
    while view_has_line(view, line) {
        let line_type = view.line[line].type_;
        if line_type == type_ {
            return Some(line);
        } else if line_type == fence {
            break;
        }
        line = line.wrapping_add(direction as isize as usize);
    }
    None
}

#[inline]
pub fn find_prev_line_by_type(view: V, line: usize, type_: LineType) -> Option<usize> {
    find_line_by_type(view, line, type_, -1, LINE_NONE)
}

#[inline]
pub fn find_next_line_by_type(view: V, line: usize, type_: LineType) -> Option<usize> {
    find_line_by_type(view, line, type_, 1, LINE_NONE)
}

#[inline]
pub fn find_prev_line_in_commit_by_type(view: V, line: usize, type_: LineType) -> Option<usize> {
    find_line_by_type(view, line, type_, -1, LINE_COMMIT)
}

#[inline]
pub fn find_next_line_in_diff_by_type(view: V, line: usize, type_: LineType) -> Option<usize> {
    find_line_by_type(view, line, type_, 1, LINE_DIFF_HEADER)
}

/// `is_initial_view(view)`.
#[inline]
pub fn is_initial_view(view: V) -> bool {
    view.prev.is_none() && view.argv.is_null()
}

/// `failed_to_load_initial_view(view)`.
#[inline]
pub fn failed_to_load_initial_view(view: V) -> bool {
    view.prev.is_none() && view.line.is_empty()
}

/// `get_view_color(view, type)`.  The view's keymap must be set.
#[inline]
pub fn get_view_color(view: V, type_: LineType) -> i32 {
    get_line_color(Some(view.keymap.expect("view keymap").name), type_)
}

/// `get_view_attr(view, type)`.  The view's keymap must be set.
#[inline]
pub fn get_view_attr(view: V, type_: LineType) -> crate::curses::attr_t {
    get_line_attr(Some(view.keymap.expect("view keymap").name), type_)
}

#[inline]
fn forward_request_to_child(child: Option<V>, request: Request) -> bool {
    displayed_views() == 2
        && child.is_some_and(|child| view_is_displayed(child) && strcmp(&child.vid, child.ops.id.get()) == 0)
}

/// C `view_request(view, request)`; `view` may be `None` (C `NULL`).
pub fn view_request(view: Option<V>, request: Request) -> Request {
    let Some(view) = view else {
        return request;
    };
    if view.lines() == 0 {
        return request;
    }

    if request == REQ_ENTER
        && Some(view) == display()[0]
        && !opt().focus_child
        && opt().send_child_enter
        && view_has_flags(view, VIEW_SEND_CHILD_ENTER)
    {
        let child = display()[1];

        if forward_request_to_child(child, request) {
            view_request(child, request);
            return REQ_NONE;
        }
    }

    if request == REQ_REFRESH && !view_can_refresh(view) {
        report!("This view can not be refreshed");
        return REQ_NONE;
    }

    (view.ops.request)(view, request, view.pos.lineno)
}

/*
 * Line utilities.
 */

/// C `box_text(line)`: the text of box line `line`.  Detached reference: valid until the
/// view's lines are modified or reset.
#[inline]
pub fn box_text(view: V, line: usize) -> &'static [u8] {
    let view = view.get();
    view.boxes.text(view.line[line].data)
}

/// The box of line `line` (C: `line->data` as `struct box *`).  Detached like [`box_text`].
#[inline]
pub fn line_box(view: V, line: usize) -> BoxRef<'static> {
    let view = view.get();
    view.boxes.get(view.line[line].data)
}

/// C `box_text_length(box)`: sum of the cell lengths.
#[inline]
pub fn box_text_length(box_: &BoxRef<'_>) -> usize {
    box_.cells().iter().map(|cell| cell.length as usize).sum()
}

/// C `add_line_at(view, pos, data, type, data_size, custom)`: insert a line at index `pos`
/// (`>= view.lines()` appends) with `Line.data = data` ([`NO_DATA`], a box id or a row
/// index — the data itself is added to its store by the caller).  Returns the line index.
pub fn add_line_at(view: V, pos: usize, data: u32, type_: LineType, custom: bool) -> Option<usize> {
    let view = view.get();
    let lines = view.line.len();
    let mut line = Line::new(type_, data);

    line.set_dirty(true);

    if pos < lines {
        if custom {
            view.custom_lines = view.custom_lines.wrapping_add(1);
        } else {
            line.set_lineno(view.line[pos].lineno());
        }

        /* C renumbers and marks dirty everything from `pos` on (the slot that the new
         * line overwrites included). */
        view.line.insert(pos, line);
        for moved in &mut view.line[pos + 1..] {
            moved.set_lineno(moved.lineno().wrapping_add(1));
            moved.set_dirty(true);
        }

        Some(pos)
    } else {
        if custom {
            view.custom_lines = view.custom_lines.wrapping_add(1);
        } else {
            line.set_lineno((lines + 1).wrapping_sub(view.custom_lines as usize) as u32);
        }
        view.line.push(line);

        Some(lines)
    }
}

/// C `add_line(view, data, type, data_size, custom)`.
#[inline]
pub fn add_line(view: V, data: u32, type_: LineType, custom: bool) -> Option<usize> {
    add_line_at(view, view.line.len(), data, type_, custom)
}

/// C `add_line_alloc(view, &row, type, extra_size, custom)`: append `row` to the view's row
/// store and add a line for it.  Unlike C the row is passed in complete (variable-length
/// text goes through `view.rows::<T>().add_text()` first); it can still be modified
/// afterwards through `view.row::<T>(line)`.
pub fn add_line_alloc<T: 'static>(view: V, row: T, type_: LineType, custom: bool) -> Option<usize> {
    let data = view.rows::<T>().add(row);
    add_line(view, data, type_, custom)
}

/// C `add_line_nodata(view, type)`.
pub fn add_line_nodata(view: V, type_: LineType) -> Option<usize> {
    add_line(view, NO_DATA, type_, false)
}

/// The common tail of `add_line_text_at_()`: `text` is the final box text.
#[inline]
fn add_line_box(mut view: V, pos: usize, text: &[u8], type_: LineType, custom: bool) -> Option<usize> {
    let data = view.boxes.add(text, type_)?;
    let line = add_line_at(view, pos, data, type_, custom)?;

    if view.ops.column_bits != 0 {
        view_column_info_update(view, line);
    }
    Some(line)
}

/// C `add_line_text_at_(view, pos, text, textlen, type, cells, custom)`: the text is
/// `text[..textlen]`.
pub fn add_line_text_at_(mut view: V, pos: usize, text: &[u8], textlen: usize, type_: LineType, cells: usize, custom: bool) -> Option<usize> {
    let text = &text[..textlen.min(text.len())];
    let line = add_line_box(view, pos, text, type_, custom)?;

    /* C copies with strncpy(): a NUL inside the text ends it, the rest of the `textlen`
     * bytes (which the cell still covers) is zero filled. */
    if let Some(nul) = memchr(text, 0) {
        let data = view.line[line].data;
        view.boxes.zero_fill_from(data, nul);
    }
    Some(line)
}

/// C `add_line_text_at(view, pos, text, type, cells)`.  `cells` is the number of cells the
/// caller is going to set afterwards with `view.boxes.set_cells()` (C: allocation hint);
/// the new box always starts with one cell of `type_` covering the text.
pub fn add_line_text_at(view: V, pos: usize, text: &[u8], type_: LineType, cells: usize) -> Option<usize> {
    let text = cstr(text);
    let mut textlen = text.len();

    /* If the filename contains a space, Git adds a tab at the end of
     * the line, to satisfy GNU patch. Drop it to correct the filename. */
    if (type_ == LINE_DIFF_ADD_FILE || type_ == LINE_DIFF_DEL_FILE) && textlen > 0 && text[textlen - 1] == b'\t' {
        textlen -= 1;
    }

    add_line_box(view, pos, &text[..textlen], type_, false)
}

/// C `add_line_text(view, text, type)`.
pub fn add_line_text(view: V, text: &[u8], type_: LineType) -> Option<usize> {
    add_line_text_at(view, view.line.len(), text, type_, 1)
}

/// C `add_line_format(view, type, fmt, ...)` with the text already formatted (see
/// `add_line_format!`).  `None` when the text does not fit `SIZEOF_STR`, like C.
pub fn add_line_format(view: V, type_: LineType, text: &[u8]) -> Option<usize> {
    /* FORMAT_BUFFER(buf, sizeof(buf), fmt, retval, false) */
    if text.len() >= SIZEOF_STR {
        return None;
    }
    add_line_text(view, text, type_)
}

/// C `append_line_format(view, line, fmt, ...)` with the text already formatted (see
/// `append_line_format!`): append to box line `line` (`view.boxes.append_text()`).
pub fn append_line_format(mut view: V, line: usize, text: &[u8]) -> bool {
    /* The formatted text ends up in a C string. */
    let text = cstr(text);
    let fmtlen = text.len();

    if fmtlen == 0 {
        return false;
    }

    let data = view.line[line].data;
    if !view.boxes.append_text(data, text) {
        return false;
    }
    view.line[line].set_dirty(true);

    if view.ops.column_bits != 0 {
        view_column_info_update(view, line);
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::{LINE_DEFAULT, LINE_DIFF_ADD, LINE_DIFF_CHUNK, LINE_DIFF_STAT};

    #[test]
    fn line_bits() {
        let mut line = Line::new(LINE_DIFF_ADD, 7);
        assert_eq!(line.lineno(), 0);
        assert!(!line.selected() && !line.dirty() && !line.search_result());
        line.set_lineno(0x1ff_ffff);
        assert_eq!(line.lineno(), 0xff_ffff);
        assert!(!line.selected() && !line.search_result());
        line.set_dirty(true);
        line.set_wrapped(true);
        line.set_search_result(true);
        line.set_lineno(42);
        assert!(line.dirty() && line.wrapped() && line.search_result());
        assert!(!line.selected() && !line.cleareol() && !line.commit_title() && !line.no_commit_refs() && !line.graph_indent());
        line.set_dirty(false);
        assert!(!line.dirty() && line.wrapped());
        assert_eq!(line.lineno(), 42);
        assert_eq!(line.type_, LINE_DIFF_ADD);
        assert_eq!(line.data, 7);
        assert!(line.has_data());
        assert!(!Line::new(LINE_DEFAULT, NO_DATA).has_data());
    }

    #[test]
    fn box_store() {
        let mut boxes = BoxStore::new();
        let a = boxes.add(b"hello world", LINE_DEFAULT).unwrap();
        let b = boxes.add(b"", LINE_DIFF_ADD).unwrap();
        let c = boxes.add(b"@@ -1,2 +3,4 @@ context", LINE_DIFF_CHUNK).unwrap();
        assert_eq!(boxes.text(a), b"hello world");
        assert_eq!(boxes.get(a).cells(), &[BoxCell::new(LINE_DEFAULT, 11)]);
        assert_eq!(boxes.get(b).cells(), &[BoxCell::new(LINE_DIFF_ADD, 0)]);
        assert_eq!(box_text_length(&boxes.get(a)), 11);

        /* diff chunk: two cells */
        assert!(boxes.set_cells(c, &[BoxCell::new(LINE_DIFF_CHUNK, 15), BoxCell::new(LINE_DIFF_STAT, 8)]));
        assert_eq!(boxes.cell_count(c), 2);
        assert_eq!(boxes.get(c).cells()[1], BoxCell::new(LINE_DIFF_STAT, 8));
        assert_eq!(box_text_length(&boxes.get(c)), 23);
        assert_eq!(boxes.text(c), b"@@ -1,2 +3,4 @@ context");

        /* stage_insert_chunk: zero the cells, then append_line_format */
        assert!(boxes.set_cells(c, &[BoxCell::new(LINE_DIFF_CHUNK, 0), BoxCell::new(LINE_DIFF_CHUNK, 0)]));
        assert!(boxes.append_text(c, b"@@ -5,6 +7,8 @@"));
        assert_eq!(boxes.text(c), b"@@ -5,6 +7,8 @@");
        assert_eq!(boxes.get(c).cells(), &[BoxCell::new(LINE_DIFF_CHUNK, 0), BoxCell::new(LINE_DIFF_CHUNK, 15)]);

        /* append to a box that is not last: text moves, others untouched */
        assert!(boxes.append_text(a, b"!!"));
        assert_eq!(boxes.text(a), b"hello world!!");
        assert_eq!(boxes.get(a).cells(), &[BoxCell::new(LINE_DEFAULT, 13)]);
        assert_eq!(boxes.text(c), b"@@ -5,6 +7,8 @@");
        assert_eq!(boxes.text(b), b"");
        assert!(boxes.append_text(a, b"?"));
        assert_eq!(boxes.text(a), b"hello world!!?");

        /* explicit cell lists, including none */
        let d = boxes.add_cells(b" file | 2 +-", &[BoxCell::new(LINE_DEFAULT, 8), BoxCell::new(LINE_DIFF_ADD, 3), BoxCell::new(LINE_DIFF_STAT, 1)]).unwrap();
        let e = boxes.add_cells(b"text", &[]).unwrap();
        let f = boxes.add_cells(b"text", &[BoxCell::new(LINE_DIFF_ADD, 4)]).unwrap();
        assert_eq!(boxes.get(d).cells().len(), 3);
        assert_eq!(boxes.get(e).cells().len(), 0);
        assert_eq!(boxes.text(e), b"text");
        assert!(!boxes.append_text(e, b"x"));
        assert_eq!(boxes.get(f).cells(), &[BoxCell::new(LINE_DIFF_ADD, 4)]);
        assert!(boxes.set_cells(d, &[BoxCell::new(LINE_DEFAULT, 12)]));
        assert_eq!(boxes.get(d).cells(), &[BoxCell::new(LINE_DEFAULT, 12)]);
        assert!(boxes.set_cells(d, &[BoxCell::new(LINE_DEFAULT, 2), BoxCell::new(LINE_DIFF_ADD, 10)]));
        assert_eq!(boxes.get(d).cells(), &[BoxCell::new(LINE_DEFAULT, 2), BoxCell::new(LINE_DIFF_ADD, 10)]);
        assert_eq!(boxes.len(), 6);

        boxes.clear();
        assert!(boxes.is_empty());
        let g = boxes.add(b"again", LINE_DEFAULT).unwrap();
        assert_eq!(g, 0);
        assert_eq!(boxes.text(g), b"again");
    }

    #[test]
    fn row_store() {
        let mut rows: RowStore<(u32, TextRef)> = RowStore::new();
        let t1 = rows.add_text(b"first");
        let t2 = rows.add_text(b"");
        let t3 = rows.add_text(b"third");
        assert_eq!(rows.add((1, t1)), 0);
        assert_eq!(rows.add((2, t2)), 1);
        assert_eq!(rows.add((3, t3)), 2);
        assert_eq!(rows.text(rows[2].1), b"third");
        assert_eq!(rows.text(rows[1].1), b"");
        assert_eq!(rows.text(TextRef::default()), b"");
        rows[0].0 = 9;
        assert_eq!(rows.rows[0].0, 9);
        rows.clear();
        assert!(rows.is_empty());
    }

    #[test]
    fn view_history() {
        let mut history: ViewHistory<usize> = ViewHistory::new();
        let pos1 = Position { offset: 1, col: 0, lineno: 5 };
        let pos2 = Position { offset: 2, col: 0, lineno: 9 };
        assert!(push_view_history_state(&mut history, &pos1, Some(&10)).is_some());
        assert!(push_view_history_state(&mut history, &pos2, Some(&10)).is_some());
        assert_eq!(history.stack.len(), 1);
        assert!(push_view_history_state(&mut history, &pos2, Some(&20)).is_some());
        assert!(push_view_history_state(&mut history, &pos2, None).is_some());
        assert_eq!(history.stack.len(), 3);
        let mut pos = Position::new();
        let mut data = 0usize;
        assert!(pop_view_history_state(&mut history, None, None));
        assert!(pop_view_history_state(&mut history, Some(&mut pos), Some(&mut data)));
        assert_eq!((pos, data), (pos2, 20));
        assert_eq!(history.position, pos2);
        reset_view_history(&mut history);
        assert!(!pop_view_history_state(&mut history, Some(&mut pos), Some(&mut data)));
    }

    #[test]
    fn flags() {
        assert!(open_in_pager_mode(OPEN_STDIN));
        assert!(open_in_pager_mode(OPEN_FORWARD_STDIN | OPEN_SPLIT));
        assert!(!open_in_pager_mode(OPEN_SPLIT | OPEN_RELOAD));
        assert_eq!(OPEN_ALWAYS_LOAD.bits(), 8 | 16 | 32 | 64 | 3);
        assert_eq!(VIEW_TREE_LIKE.bits(), 1 << 19);
        assert_eq!(view_column_bit(ViewColumnType::TEXT), 1 << 12);
        assert_eq!(std::mem::size_of::<BoxCell>(), 8);
        assert_eq!(std::mem::size_of::<TextRef>(), 8);
    }
}
