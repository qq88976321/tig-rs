//! refs.c / refs.h — the refs view.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;

/// `refs_ops`
pub static REFS_OPS: ViewOps = ViewOps {
    type_: "reference",
    id: OpsId::Head,
    flags: ViewFlag(VIEW_REFRESH.0 | VIEW_SORTABLE.0 | VIEW_LOG_LIKE.0),
    private_new: None,
    open: refs_open,
    read: Some(refs_read),
    draw: crate::draw::view_column_draw,
    request: refs_request,
    grep: crate::view::view_column_grep,
    select: refs_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::COMMIT_TITLE) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::REF),
    get_column_data: Some(refs_get_column_data),
};

/// `DEFINE_VIEW(refs)`: `struct view refs_view`.
pub static REFS_VIEW: Global<View> = Global::new(View::new("refs", &REFS_OPS));

/// `&refs_view`
#[inline]
pub fn refs_view() -> V {
    V::from_global(&REFS_VIEW)
}

/// `open_refs_view(prev, flags)`
#[inline]
pub fn open_refs_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, refs_view(), flags);
}

/// `refs_ops.open`: Open and read in all view content.
fn refs_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("refs_open")
}

/// `refs_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn refs_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("refs_read")
}

/// `refs_ops.request`: Handle a request for the selected line.
fn refs_request(view: V, request: Request, line: usize) -> Request {
    todo!("refs_request")
}

/// `refs_ops.select`: Select a line.
fn refs_select(view: V, line: usize) {
    todo!("refs_select")
}

/// `refs_ops.get_column_data`: Extract the column data of a line.
fn refs_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    todo!("refs_get_column_data")
}
