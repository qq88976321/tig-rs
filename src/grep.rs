//! grep.c / grep.h — the grep view.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;

/// `struct grep_state`: the grep view's private state.
#[derive(Debug, Default)]
pub struct GrepState {
    /// The file of the previous line (C: pointer into the `get_path()` cache).
    pub last_file: Option<&'static [u8]>,
    pub no_file_group: bool,
}

/// `grep_ops`
pub static GREP_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::None,
    flags: ViewFlag(VIEW_REFRESH.0 | VIEW_GREP_LIKE.0),
    private_new: Some(new_private::<GrepState>),
    open: grep_open,
    read: Some(grep_read),
    draw: crate::draw::view_column_draw,
    request: grep_request,
    grep: crate::view::view_column_grep,
    select: grep_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::FILE_NAME) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(grep_get_column_data),
};

/// `DEFINE_VIEW(grep)`: `struct view grep_view`.
pub static GREP_VIEW: Global<View> = Global::new(View::new("grep", &GREP_OPS));

/// `&grep_view`
#[inline]
pub fn grep_view() -> V {
    V::from_global(&GREP_VIEW)
}

/// C `open_grep_view(prev)`.
pub fn open_grep_view(prev: Option<V>) {
    todo!("open_grep_view")
}

/// `grep_ops.open`: Open and read in all view content.
fn grep_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("grep_open")
}

/// `grep_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn grep_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("grep_read")
}

/// `grep_ops.request`: Handle a request for the selected line.
fn grep_request(view: V, request: Request, line: usize) -> Request {
    todo!("grep_request")
}

/// `grep_ops.select`: Select a line.
fn grep_select(view: V, line: usize) {
    todo!("grep_select")
}

/// `grep_ops.get_column_data`: Extract the column data of a line.
fn grep_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    todo!("grep_get_column_data")
}
