//! status.c / status.h — the status view.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::line::LineType;
use crate::string::{BString, Rev};

/// `status.old` / `status.new`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusFile {
    pub mode: libc::mode_t,
    pub rev: Rev,
    /// `char name[SIZEOF_STR]`
    pub name: BString,
}

/// `struct status`: one changed file, as passed between the status, stage and main views.
///
/// This is the interchange type (C: a 2148 byte struct).  The status view's *rows* should
/// be a compact `Copy` struct with [`TextRef`] names in `view.rows::<..>()` (no `Vec` per
/// line) from which a `Status` is built on demand; that row type is private to this module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub status: u8,
    pub old: StatusFile,
    pub new: StatusFile,
}

pub fn status_update_file(status: &mut Status, type_: LineType) -> bool {
    todo!("status_update_file")
}

pub fn status_update_files(view: V, line: usize) -> bool {
    todo!("status_update_files")
}

/// C `status_get_diff(file, buf, bufsize)`: parse one raw diff line (`buf[..bufsize]` is
/// `buf` here).
pub fn status_get_diff(file: &mut Status, buf: &[u8]) -> bool {
    todo!("status_get_diff")
}

pub fn status_revert(status: Option<&mut Status>, type_: LineType, has_none: bool) -> bool {
    todo!("status_revert")
}

pub fn status_exists(view: V, status: Option<&Status>, type_: LineType) -> bool {
    todo!("status_exists")
}

/// C `status_stage_info_(buf, bufsize, type, status)`; `status` `None` is C `NULL`.
pub fn status_stage_info_(buf: &mut BString, bufsize: usize, type_: LineType, status: Option<&Status>) -> bool {
    todo!("status_stage_info_")
}

/// `status_stage_info(buf, type, status)` for a `buf` that is a `char[SIZEOF_REF]` in C
/// (`view->ref`): pass the C array size explicitly.
#[inline]
pub fn status_stage_info(buf: &mut BString, bufsize: usize, type_: LineType, status: Option<&Status>) -> bool {
    status_stage_info_(buf, bufsize, type_, status)
}

/// `status_ops`
pub static STATUS_OPS: ViewOps = ViewOps {
    type_: "file",
    id: OpsId::None,
    flags: ViewFlag(VIEW_CUSTOM_STATUS.0 | VIEW_SEND_CHILD_ENTER.0 | VIEW_STATUS_LIKE.0 | VIEW_FILE_FILTER.0 | VIEW_REFRESH.0),
    private_new: None,
    open: status_open,
    read: None,
    draw: crate::draw::view_column_draw,
    request: status_request,
    grep: crate::view::view_column_grep,
    select: status_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::FILE_NAME) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::STATUS),
    get_column_data: Some(status_get_column_data),
};

/// `DEFINE_VIEW(status)`: `struct view status_view`.
pub static STATUS_VIEW: Global<View> = Global::new(View::new("status", &STATUS_OPS));

/// `&status_view`
#[inline]
pub fn status_view() -> V {
    V::from_global(&STATUS_VIEW)
}

/// C `open_status_view(prev, untracked_only, flags)`.
pub fn open_status_view(prev: Option<V>, untracked_only: bool, flags: OpenFlags) {
    todo!("open_status_view")
}

/// `status_ops.open`: Open and read in all view content.
fn status_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("status_open")
}

/// `status_ops.request`: Handle a request for the selected line.
fn status_request(view: V, request: Request, line: usize) -> Request {
    todo!("status_request")
}

/// `status_ops.select`: Select a line.
fn status_select(view: V, line: usize) {
    todo!("status_select")
}

/// `status_ops.get_column_data`: Extract the column data of a line.
fn status_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    todo!("status_get_column_data")
}
