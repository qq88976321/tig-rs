//! diff.c / diff.h — the diff view and the helpers shared by diff-like views.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::io::Io;
use crate::string::BString;

/// `struct diff_state`: private state of the diff and pager views; embedded in
/// `StageState`.
#[derive(Debug, Default)]
pub struct DiffState {
    pub after_commit_title: bool,
    pub after_diff: bool,
    pub reading_diff_chunk: bool,
    pub reading_diff_stat: bool,
    pub combined_diff: bool,
    pub adding_describe_ref: bool,
    pub highlight: bool,
    pub stage: bool,
    pub parents: u32,
    pub file: Option<BString>,
    pub lineno: u32,
    pub pos: Position,
    pub view_io: Io,
}

pub fn diff_common_edit(view: V, request: Request, line: usize) -> Request {
    todo!("diff_common_edit")
}

/// C `diff_common_read(view, data, state)`; `data` is the line (C string).
pub fn diff_common_read(view: V, data: &[u8], state: &mut DiffState) -> bool {
    todo!("diff_common_read")
}

pub fn diff_common_enter(view: V, request: Request, line: usize) -> Request {
    todo!("diff_common_enter")
}

/// C `diff_common_add_diff_stat(view, text, offset)` -> line index.
pub fn diff_common_add_diff_stat(view: V, text: &[u8], offset: usize) -> Option<usize> {
    todo!("diff_common_add_diff_stat")
}

/// C `diff_common_select(view, line, changes_msg)`; `changes_msg` `None` is C `NULL`.
pub fn diff_common_select(view: V, line: usize, changes_msg: Option<&[u8]>) {
    todo!("diff_common_select")
}

pub fn diff_save_line(view: V, state: &mut DiffState, flags: OpenFlags) {
    todo!("diff_save_line")
}

pub fn diff_restore_line(view: V, state: &mut DiffState) {
    todo!("diff_restore_line")
}

pub fn diff_init_highlight(view: V, state: &mut DiffState) -> StatusCode {
    todo!("diff_init_highlight")
}

pub fn diff_done_highlight(state: &mut DiffState) -> bool {
    todo!("diff_done_highlight")
}

pub fn diff_get_lineno(view: V, line: usize, old: bool) -> u32 {
    todo!("diff_get_lineno")
}

/// C `diff_get_pathname(view, line, old)`: `None` when no file name is found.  Detached
/// reference into the view's box text.
pub fn diff_get_pathname(view: V, line: usize, old: bool) -> Option<&'static [u8]> {
    todo!("diff_get_pathname")
}

/// `diff_ops`
pub static DIFF_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::Commit,
    flags: ViewFlag(VIEW_DIFF_LIKE.0 | VIEW_ADD_DESCRIBE_REF.0 | VIEW_ADD_PAGER_REFS.0 | VIEW_FILE_FILTER.0 | VIEW_REFRESH.0 | VIEW_FLEX_WIDTH.0),
    private_new: Some(new_private::<DiffState>),
    open: diff_open,
    read: Some(diff_read),
    draw: crate::draw::view_column_draw,
    request: diff_request,
    grep: crate::view::view_column_grep,
    select: diff_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(crate::pager::pager_get_column_data),
};

/// `DEFINE_VIEW(diff)`: `struct view diff_view`.
pub static DIFF_VIEW: Global<View> = Global::new(View::new("diff", &DIFF_OPS));

/// `&diff_view`
#[inline]
pub fn diff_view() -> V {
    V::from_global(&DIFF_VIEW)
}

/// `open_diff_view(prev, flags)`
#[inline]
pub fn open_diff_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, diff_view(), flags);
}

/// `diff_ops.open`: Open and read in all view content.
fn diff_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("diff_open")
}

/// `diff_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn diff_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("diff_read")
}

/// `diff_ops.request`: Handle a request for the selected line.
fn diff_request(view: V, request: Request, line: usize) -> Request {
    todo!("diff_request")
}

/// `diff_ops.select`: Select a line.
fn diff_select(view: V, line: usize) {
    todo!("diff_select")
}
