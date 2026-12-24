//! reflog.c / reflog.h — the reflog view (rows and state are those of the main view).

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;

/// `reflog_ops`
pub static REFLOG_OPS: ViewOps = ViewOps {
    type_: "reference",
    id: OpsId::Head,
    flags: ViewFlag(VIEW_LOG_LIKE.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<crate::main_view::MainState>),
    open: reflog_open,
    read: Some(crate::main_view::main_read),
    draw: crate::draw::view_column_draw,
    request: reflog_request,
    grep: crate::view::view_column_grep,
    select: crate::main_view::main_select,
    done: Some(crate::main_view::main_done),
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::COMMIT_TITLE) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER),
    get_column_data: Some(crate::main_view::main_get_column_data),
};

/// `DEFINE_VIEW(reflog)`: `struct view reflog_view`.
pub static REFLOG_VIEW: Global<View> = Global::new(View::new("reflog", &REFLOG_OPS));

/// `&reflog_view`
#[inline]
pub fn reflog_view() -> V {
    V::from_global(&REFLOG_VIEW)
}

/// `open_reflog_view(prev, flags)`
#[inline]
pub fn open_reflog_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, reflog_view(), flags);
}

/// `reflog_ops.open`: Open and read in all view content.
fn reflog_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("reflog_open")
}

/// `reflog_ops.request`: Handle a request for the selected line.
fn reflog_request(view: V, request: Request, line: usize) -> Request {
    todo!("reflog_request")
}
