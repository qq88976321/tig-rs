//! pager.c / pager.h — the pager view and the helpers shared by pager-like views.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::line::LineType;

/// C `pager_common_read(view, data, type, &line)`: add `data` (`None`: C `NULL`, nothing to
/// add) as a line of `type_`, wrapping it if `wrap-lines` is on.  The index of the (first)
/// added line is stored in `line` if given.
pub fn pager_common_read(view: V, data: Option<&[u8]>, type_: LineType, line: Option<&mut Option<usize>>) -> bool {
    todo!("pager_common_read")
}

/// `pager_ops`
pub static PAGER_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::None,
    flags: ViewFlag(VIEW_OPEN_DIFF.0 | VIEW_NO_REF.0 | VIEW_NO_GIT_DIR.0),
    private_new: Some(new_private::<crate::diff::DiffState>),
    open: pager_open,
    read: Some(pager_read),
    draw: crate::draw::view_column_draw,
    request: pager_request,
    grep: crate::view::view_column_grep,
    select: pager_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(pager_get_column_data),
};

/// `DEFINE_VIEW(pager)`: `struct view pager_view`.
pub static PAGER_VIEW: Global<View> = Global::new(View::new("pager", &PAGER_OPS));

/// `&pager_view`
#[inline]
pub fn pager_view() -> V {
    V::from_global(&PAGER_VIEW)
}

/// `open_pager_view(prev, flags)`
#[inline]
pub fn open_pager_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, pager_view(), flags);
}

/// `pager_ops.open`: Open and read in all view content.
fn pager_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("pager_open")
}

/// `pager_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn pager_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("pager_read")
}

/// `pager_ops.request`: Handle a request for the selected line.
pub fn pager_request(view: V, request: Request, line: usize) -> Request {
    todo!("pager_request")
}

/// `pager_ops.select`: Select a line.
pub fn pager_select(view: V, line: usize) {
    todo!("pager_select")
}

/// `pager_ops.get_column_data`: Extract the column data of a line.
pub fn pager_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    todo!("pager_get_column_data")
}
