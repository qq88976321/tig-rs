//! main.c / main.h — the main (commit log) view; its row type and read/select functions are
//! shared with the reflog and stash views.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::graph::{Graph, GraphCanvas};
use crate::line::LineType;
use crate::string::{BString, Rev};
use crate::util::{Ident, Time};

/// `struct commit`: the row type of the main, reflog and stash views
/// (`view.rows::<Commit>()`, `view.row::<Commit>(line)`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Commit {
    /// SHA1 ID.
    pub id: Rev,
    /// Author of the commit.
    pub author: Option<&'static Ident>,
    /// Date from the author ident.
    pub author_time: Time,
    /// Committer.
    pub committer: Option<&'static Ident>,
    /// Date from the committer ident.
    pub commit_time: Time,
    /// Ancestry chain graphics.
    pub graph: GraphCanvas,
    /// First line of the commit message (C: `char title[1]` flexible member): text in the
    /// row store arena, `view.rows::<Commit>().text(commit.title)`.
    pub title: TextRef,
}

/// `struct main_state`: private state of the main, reflog and stash views.
#[derive(Default)]
pub struct MainState {
    pub graph: Option<Box<Graph>>,
    pub current: Commit,
    /// `char **reflog` + `reflogs`
    pub reflog: Vec<BString>,
    pub reflog_width: i32,
    /// `char reflogmsg[SIZEOF_STR / 2]`
    pub reflogmsg: BString,
    pub goto_line_type: LineType,
    pub in_header: bool,
    pub with_graph: bool,
    pub first_parent: bool,
    pub add_changes_staged: bool,
    pub add_changes_unstaged: bool,
    pub add_changes_untracked: bool,
    pub has_notes: bool,
}

/// C `main_status_exists(view, type)`.
pub fn main_status_exists(view: V, type_: LineType) -> bool {
    todo!("main_status_exists")
}

/// `main_ops`
pub static MAIN_OPS: ViewOps = ViewOps {
    type_: "commit",
    id: OpsId::Head,
    flags: ViewFlag(VIEW_SEND_CHILD_ENTER.0 | VIEW_FILE_FILTER.0 | VIEW_REV_FILTER.0 | VIEW_LOG_LIKE.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<MainState>),
    open: main_open,
    read: Some(main_read),
    draw: crate::draw::view_column_draw,
    request: main_request,
    grep: crate::view::view_column_grep,
    select: main_select,
    done: Some(main_done),
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::COMMIT_TITLE) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER),
    get_column_data: Some(main_get_column_data),
};

/// `DEFINE_VIEW(main)`: `struct view main_view`.
pub static MAIN_VIEW: Global<View> = Global::new(View::new("main", &MAIN_OPS));

/// `&main_view`
#[inline]
pub fn main_view() -> V {
    V::from_global(&MAIN_VIEW)
}

/// `open_main_view(prev, flags)`
#[inline]
pub fn open_main_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, main_view(), flags);
}

/// `main_ops.open`: Open and read in all view content.
fn main_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("main_open")
}

/// `main_ops.read`: Read one line (`None`: end of data); updates `view.line`.
pub fn main_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("main_read")
}

/// `main_ops.request`: Handle a request for the selected line.
pub fn main_request(view: V, request: Request, line: usize) -> Request {
    todo!("main_request")
}

/// `main_ops.select`: Select a line.
pub fn main_select(view: V, line: usize) {
    todo!("main_select")
}

/// `main_ops.done`: Release resources when reloading the view.
pub fn main_done(view: V) {
    todo!("main_done")
}

/// `main_ops.get_column_data`: Extract the column data of a line.
pub fn main_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    todo!("main_get_column_data")
}
