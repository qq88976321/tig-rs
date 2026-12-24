//! blame.c / blame.h — the blame view.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::parse::{BlameCommit, BlameHeader};
use crate::string::{BString, Rev};

/// `struct blame_history_state`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlameHistoryState {
    /// SHA1 ID.
    pub id: Rev,
    /// Name of file (C: pointer into the `get_path()` cache).
    pub filename: Option<&'static [u8]>,
}

/// `struct blame_state`: the blame view's private state.
#[derive(Debug, Default)]
pub struct BlameState {
    /// The commit currently being read (C: `struct blame_commit *` into the commit list;
    /// the representation of the commit list is up to this module).
    pub commit: Option<usize>,
    pub header: BlameHeader,
    /// `char author[SIZEOF_STR]`
    pub author: BString,
    /// `char committer[SIZEOF_STR]`
    pub committer: BString,
    pub auto_filename_display: bool,
    pub filename: Option<&'static [u8]>,
    /// The history state for the current view is cached in the view
    /// state so it always matches what was used to load the current blame
    /// view.
    pub history_state: BlameHistoryState,
    /// Storage for the `struct blame_commit`s referenced by the rows.
    pub commits: Vec<BlameCommit>,
}

/// `blame_ops`
pub static BLAME_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::Commit,
    flags: ViewFlag(VIEW_SEND_CHILD_ENTER.0 | VIEW_BLAME_LIKE.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<BlameState>),
    open: blame_open,
    read: Some(blame_read),
    draw: crate::draw::view_column_draw,
    request: blame_request,
    grep: crate::view::view_column_grep,
    select: blame_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::FILE_NAME) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(blame_get_column_data),
};

/// `DEFINE_VIEW(blame)`: `struct view blame_view`.
pub static BLAME_VIEW: Global<View> = Global::new(View::new("blame", &BLAME_OPS));

/// `&blame_view`
#[inline]
pub fn blame_view() -> V {
    V::from_global(&BLAME_VIEW)
}

/// `open_blame_view(prev, flags)`
#[inline]
pub fn open_blame_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, blame_view(), flags);
}

/// `blame_ops.open`: Open and read in all view content.
fn blame_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("blame_open")
}

/// `blame_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn blame_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("blame_read")
}

/// `blame_ops.request`: Handle a request for the selected line.
fn blame_request(view: V, request: Request, line: usize) -> Request {
    todo!("blame_request")
}

/// `blame_ops.select`: Select a line.
fn blame_select(view: V, line: usize) {
    todo!("blame_select")
}

/// `blame_ops.get_column_data`: Extract the column data of a line.
fn blame_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    todo!("blame_get_column_data")
}
