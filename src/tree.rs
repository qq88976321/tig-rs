//! tree.c / tree.h — the tree view.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::string::Rev;
use crate::util::{Ident, Time};

/// `struct tree_state`: the tree view's private state.
#[derive(Debug, Default)]
pub struct TreeState {
    /// `char commit[SIZEOF_REV]`
    pub commit: Rev,
    pub author: Option<&'static Ident>,
    pub author_time: Time,
    pub committer: Option<&'static Ident>,
    pub commit_time: Time,
    pub read_date: bool,
}

/// C `open_blob_editor(id, name, lineno)`; `name` `None` is C `NULL`.
pub fn open_blob_editor(id: &[u8], name: Option<&[u8]>, lineno: u32) {
    todo!("open_blob_editor")
}

/// `tree_ops`
pub static TREE_OPS: ViewOps = ViewOps {
    type_: "file",
    id: OpsId::Commit,
    flags: ViewFlag(VIEW_SEND_CHILD_ENTER.0 | VIEW_SORTABLE.0 | VIEW_TREE_LIKE.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<TreeState>),
    open: tree_open,
    read: Some(tree_read),
    draw: tree_draw,
    request: tree_request,
    grep: crate::view::view_column_grep,
    select: tree_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::FILE_NAME) | view_column_bit(ViewColumnType::FILE_SIZE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::MODE),
    get_column_data: Some(tree_get_column_data),
};

/// `DEFINE_VIEW(tree)`: `struct view tree_view`.
pub static TREE_VIEW: Global<View> = Global::new(View::new("tree", &TREE_OPS));

/// `&tree_view`
#[inline]
pub fn tree_view() -> V {
    V::from_global(&TREE_VIEW)
}

/// `open_tree_view(prev, flags)`
#[inline]
pub fn open_tree_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, tree_view(), flags);
}

/// `tree_ops.open`: Open and read in all view content.
fn tree_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("tree_open")
}

/// `tree_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn tree_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("tree_read")
}

/// `tree_ops.draw`: Draw one line.
fn tree_draw(view: V, line: usize, lineno: u32) -> bool {
    todo!("tree_draw")
}

/// `tree_ops.request`: Handle a request for the selected line.
fn tree_request(view: V, request: Request, line: usize) -> Request {
    todo!("tree_request")
}

/// `tree_ops.select`: Select a line.
fn tree_select(view: V, line: usize) {
    todo!("tree_select")
}

/// `tree_ops.get_column_data`: Extract the column data of a line.
fn tree_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    todo!("tree_get_column_data")
}
