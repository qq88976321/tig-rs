//! log.c / log.h — the log view.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::line::LineType;

/// `struct log_state`: the log view's private state.
#[derive(Debug, Default)]
pub struct LogState {
    /// Used for tracking when we need to recalculate the previous
    /// commit, for example when the user scrolls up or uses the page
    /// up/down in the log view.
    pub last_lineno: i32,
    pub graph_indent: usize,
    pub last_type: LineType,
    pub commit_title_read: bool,
    pub after_commit_header: bool,
    pub reading_diff_stat: bool,
}

/// `log_ops`
pub static LOG_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::Head,
    flags: ViewFlag(VIEW_ADD_PAGER_REFS.0 | VIEW_OPEN_DIFF.0 | VIEW_SEND_CHILD_ENTER.0 | VIEW_FILE_FILTER.0 | VIEW_REV_FILTER.0 | VIEW_LOG_LIKE.0 | VIEW_REFRESH.0 | VIEW_FLEX_WIDTH.0),
    private_new: Some(new_private::<LogState>),
    open: log_open,
    read: Some(log_read),
    draw: crate::draw::view_column_draw,
    request: log_request,
    grep: crate::view::view_column_grep,
    select: log_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(crate::pager::pager_get_column_data),
};

/// `DEFINE_VIEW(log)`: `struct view log_view`.
pub static LOG_VIEW: Global<View> = Global::new(View::new("log", &LOG_OPS));

/// `&log_view`
#[inline]
pub fn log_view() -> V {
    V::from_global(&LOG_VIEW)
}

/// `open_log_view(prev, flags)`
#[inline]
pub fn open_log_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, log_view(), flags);
}

/// `log_ops.open`: Open and read in all view content.
fn log_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("log_open")
}

/// `log_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn log_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("log_read")
}

/// `log_ops.request`: Handle a request for the selected line.
fn log_request(view: V, request: Request, line: usize) -> Request {
    todo!("log_request")
}

/// `log_ops.select`: Select a line.
fn log_select(view: V, line: usize) {
    todo!("log_select")
}
