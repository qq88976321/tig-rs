//! stash.c / stash.h — the stash view (rows and state are those of the main view).

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;

/// `stash_ops`
pub static STASH_OPS: ViewOps = ViewOps {
    type_: "stash",
    id: OpsId::None,
    flags: ViewFlag(VIEW_SEND_CHILD_ENTER.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<crate::main_view::MainState>),
    open: stash_open,
    read: Some(crate::main_view::main_read),
    draw: crate::draw::view_column_draw,
    request: stash_request,
    grep: crate::view::view_column_grep,
    select: stash_select,
    done: Some(crate::main_view::main_done),
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMIT_TITLE) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER),
    get_column_data: Some(crate::main_view::main_get_column_data),
};

/// `DEFINE_VIEW(stash)`: `struct view stash_view`.
pub static STASH_VIEW: Global<View> = Global::new(View::new("stash", &STASH_OPS));

/// `&stash_view`
#[inline]
pub fn stash_view() -> V {
    V::from_global(&STASH_VIEW)
}

/// `open_stash_view(prev, flags)`
#[inline]
pub fn open_stash_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, stash_view(), flags);
}

/// `stash_ops.open`: Open and read in all view content.
fn stash_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("stash_open")
}

/// `stash_ops.request`: Handle a request for the selected line.
fn stash_request(view: V, request: Request, line: usize) -> Request {
    todo!("stash_request")
}

/// `stash_ops.select`: Select a line.
fn stash_select(view: V, line: usize) {
    todo!("stash_select")
}
