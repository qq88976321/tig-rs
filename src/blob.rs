//! blob.c / blob.h — the blob view.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::string::BString;

/// `struct blob_state`: the blob view's private state.
#[derive(Debug, Default)]
pub struct BlobState {
    /// `char commit[SIZEOF_REF]`
    pub commit: BString,
    pub file: Option<BString>,
}

/// `blob_ops`
pub static BLOB_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::Blob,
    flags: ViewFlag(VIEW_NO_FLAGS.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<BlobState>),
    open: blob_open,
    read: Some(blob_read),
    draw: crate::draw::view_column_draw,
    request: blob_request,
    grep: crate::view::view_column_grep,
    select: blob_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(crate::pager::pager_get_column_data),
};

/// `DEFINE_VIEW(blob)`: `struct view blob_view`.
pub static BLOB_VIEW: Global<View> = Global::new(View::new("blob", &BLOB_OPS));

/// `&blob_view`
#[inline]
pub fn blob_view() -> V {
    V::from_global(&BLOB_VIEW)
}

/// C `open_blob_view(prev, flags)`.
pub fn open_blob_view(prev: Option<V>, flags: OpenFlags) {
    todo!("open_blob_view")
}

/// `blob_ops.open`: Open and read in all view content.
fn blob_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("blob_open")
}

/// `blob_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn blob_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("blob_read")
}

/// `blob_ops.request`: Handle a request for the selected line.
fn blob_request(view: V, request: Request, line: usize) -> Request {
    todo!("blob_request")
}

/// `blob_ops.select`: Select a line.
fn blob_select(view: V, line: usize) {
    todo!("blob_select")
}
