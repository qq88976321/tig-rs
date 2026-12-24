//! view.c / view.h — the generic view: lines, columns, navigation, loading.
//!
//! See `PORTING.md` ("Skeleton API notes") for the conventions.  Summary:
//!
//! * `struct view *` is [`V`] (Copy handle), `struct line *` is a line index (`usize`).
//! * `view->lines` is [`View::lines()`] (`view.line.len()`).
//! * Text lines live in `view.boxes` ([`BoxStore`]); `Line.data` is the box id.
//! * Typed rows live in `view.rows::<Row>()` ([`RowStore`]); `Line.data` is the row index.
//! * `view->private` is `view.private::<State>()`.

use std::any::Any;
use std::ops::{Deref, DerefMut};

use crate::argv::{argv_env, Argv, ArgvEnv};
use crate::curses::WINDOW;
use crate::graph::{Graph, GraphCanvas};
use crate::io::{Encoding, Io};
use crate::keys::KeymapRef;
use crate::line::{get_line_attr, get_line_color, LineType, LINE_COMMIT, LINE_DIFF_HEADER, LINE_NONE};
use crate::options::ViewColumnOptions;
use crate::refdb::Ref;
use crate::request::Request;
use crate::string::BString;
use crate::types::{enum_name, ViewColumnType, VIEW_COLUMN_TYPE_MAP};
use crate::util::{Global, Ident, StatusCode, Time};
use crate::watch::Watch;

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
}

impl BoxStore {
    pub const fn new() -> BoxStore {
        BoxStore { text: Vec::new(), recs: Vec::new(), cells: Vec::new() }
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
    }

    /// Bytes of heap memory in use (for diagnostics).
    pub fn memory_usage(&self) -> usize {
        self.text.capacity() + self.recs.capacity() * std::mem::size_of::<BoxRec>() + self.cells.capacity() * std::mem::size_of::<BoxCell>()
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
        Line { type_, bits: 0, data }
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
            curline: 0,
            curtype: LineType(0),
            col: 0,
            force_redraw: false,
            argv: Argv::new(),
            dir: None,
            io: Io::new(),
            pipe: false,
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

pub fn goto_view_line(view: V, offset: usize, lineno: usize) -> bool {
    todo!("goto_view_line")
}

pub fn select_view_line(view: V, lineno: usize) {
    todo!("select_view_line")
}

pub fn do_scroll_view(view: V, lines: i32) {
    todo!("do_scroll_view")
}

pub fn scroll_view(view: V, request: Request) {
    todo!("scroll_view")
}

pub fn move_view(view: V, request: Request) {
    todo!("move_view")
}

pub fn goto_id(view: V, expression: &[u8], from_start: bool, save_search: bool) {
    todo!("goto_id")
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
 * View opening
 */

pub fn split_view(prev: V, view: V) {
    todo!("split_view")
}

pub fn maximize_view(view: V, redraw: bool) {
    todo!("maximize_view")
}

pub fn load_view(view: V, prev: Option<V>, flags: OpenFlags) {
    todo!("load_view")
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

pub fn open_view(prev: Option<V>, view: V, flags: OpenFlags) {
    todo!("open_view")
}

pub fn open_argv<S: AsRef<[u8]>>(prev: Option<V>, view: V, argv: &[S], dir: Option<&[u8]>, flags: OpenFlags) {
    todo!("open_argv")
}

pub fn view_exec(view: V, flags: OpenFlags) -> bool {
    todo!("view_exec")
}

/*
 * Various utilities.
 */

/// `get_sort_field(view)`: `view->sort.current->type`.
#[inline]
pub fn get_sort_field(view: V) -> ViewColumnType {
    unsafe { (*view.sort.current).type_ }
}

pub fn resort_view(view: V, renumber: bool) {
    todo!("resort_view")
}

pub fn sort_view(view: V, change_field: bool) {
    todo!("sort_view")
}

pub fn get_view_column(view: V, type_: ViewColumnType) -> Option<&'static mut ViewColumn> {
    foreach_view_column(view.columns).find(|column| column.type_ == type_)
}

/// The generic `ops.grep`.
pub fn view_column_grep(view: V, line: usize) -> bool {
    todo!("view_column_grep")
}

pub fn view_column_info_changed(view: V, update: bool) -> bool {
    todo!("view_column_info_changed")
}

pub fn view_column_reset(view: V) {
    todo!("view_column_reset")
}

pub fn view_column_info_update(view: V, line: usize) -> bool {
    todo!("view_column_info_update")
}

/// C `parse_view_config(&column, view_name, argv)`: (re)build the column list for the
/// `<view_name>-view` option; `column` is the option variable (`&mut opt().main_view`).
pub fn parse_view_config<S: AsRef<[u8]>>(column: &mut *mut ViewColumn, view_name: &[u8], argv: &[S]) -> StatusCode {
    todo!("parse_view_config")
}

/// C `parse_view_column_config(view_name, type, option_name, argv)`; `option_name` may be
/// `None` (C `NULL`: `argv` holds `name:value` expressions).
pub fn parse_view_column_config<S: AsRef<[u8]>>(view_name: &[u8], type_: ViewColumnType, option_name: Option<&[u8]>, argv: &[S]) -> StatusCode {
    todo!("parse_view_column_config")
}

/// C `format_view_config(column, buf, bufsize)`.
pub fn format_view_config(column: *mut ViewColumn, buf: &mut BString, bufsize: usize) -> StatusCode {
    todo!("format_view_config")
}

pub fn view_has_wrapped_lines(view: V) -> bool {
    todo!("view_has_wrapped_lines")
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

/// C `view_request(view, request)`; `view` may be `None` (C `NULL`).
pub fn view_request(view: Option<V>, request: Request) -> Request {
    todo!("view_request")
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

/// C `reset_view(view)`.  Must call [`View::reset_line_data`] for the storage part.
pub fn reset_view(view: V) {
    todo!("reset_view")
}

/// C `begin_update(view, dir, argv, flags)`; `argv` `None` is C `NULL` (keep `view.argv`).
pub fn begin_update<S: AsRef<[u8]>>(view: V, dir: Option<&[u8]>, argv: Option<&[S]>, flags: OpenFlags) -> StatusCode {
    todo!("begin_update")
}

/// `begin_update(view, NULL, NULL, flags)` (avoids naming the argv element type).
#[inline]
pub fn begin_update_prepared(view: V, flags: OpenFlags) -> StatusCode {
    begin_update::<&[u8]>(view, None, None, flags)
}

pub fn end_update(view: V, force: bool) {
    todo!("end_update")
}

pub fn update_view(view: V) -> bool {
    todo!("update_view")
}

pub fn update_view_title(view: V) {
    todo!("update_view_title")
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
    todo!("add_line_at")
}

/// C `add_line(view, data, type, data_size, custom)`.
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

/// C `add_line_text(view, text, type)`.
pub fn add_line_text(view: V, text: &[u8], type_: LineType) -> Option<usize> {
    add_line_text_at(view, view.line.len(), text, type_, 1)
}

/// C `add_line_text_at(view, pos, text, type, cells)`.  `cells` is the number of cells the
/// caller is going to set afterwards with `view.boxes.set_cells()` (C: allocation hint);
/// the new box always starts with one cell of `type_` covering the text.
pub fn add_line_text_at(view: V, pos: usize, text: &[u8], type_: LineType, cells: usize) -> Option<usize> {
    todo!("add_line_text_at")
}

/// C `add_line_text_at_(view, pos, text, textlen, type, cells, custom)`: the text is
/// `text[..textlen]`.
pub fn add_line_text_at_(view: V, pos: usize, text: &[u8], textlen: usize, type_: LineType, cells: usize, custom: bool) -> Option<usize> {
    todo!("add_line_text_at_")
}

/// C `add_line_format(view, type, fmt, ...)` with the text already formatted (see
/// `add_line_format!`).  `None` when the text does not fit `SIZEOF_STR`, like C.
pub fn add_line_format(view: V, type_: LineType, text: &[u8]) -> Option<usize> {
    todo!("add_line_format")
}

/// C `append_line_format(view, line, fmt, ...)` with the text already formatted (see
/// `append_line_format!`): append to box line `line` (`view.boxes.append_text()`).
pub fn append_line_format(view: V, line: usize, text: &[u8]) -> bool {
    todo!("append_line_format")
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
