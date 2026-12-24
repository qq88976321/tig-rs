//! stage.c / stage.h — the stage view.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::diff::DiffState;
use crate::line::LineType;
use crate::status::Status;

/// `struct stage_state`: the stage view's private state.  (Functions shared with the diff
/// view get `&mut state.diff` passed explicitly, as in C.)
#[derive(Debug, Default)]
pub struct StageState {
    pub diff: DiffState,
}

/// `stage_ops`
pub static STAGE_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::Status,
    flags: ViewFlag(VIEW_DIFF_LIKE.0 | VIEW_REFRESH.0 | VIEW_FLEX_WIDTH.0),
    private_new: Some(new_private::<StageState>),
    open: stage_open,
    read: Some(stage_read),
    draw: crate::draw::view_column_draw,
    request: stage_request,
    grep: crate::view::view_column_grep,
    select: stage_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(crate::pager::pager_get_column_data),
};

/// `DEFINE_VIEW(stage)`: `struct view stage_view`.
pub static STAGE_VIEW: Global<View> = Global::new(View::new("stage", &STAGE_OPS));

/// `&stage_view`
#[inline]
pub fn stage_view() -> V {
    V::from_global(&STAGE_VIEW)
}

/// C `open_stage_view(prev, status, type, flags)`; `status` `None` is C `NULL`.
pub fn open_stage_view(prev: Option<V>, status: Option<&Status>, type_: LineType, flags: OpenFlags) {
    todo!("open_stage_view")
}

/// `stage_ops.open`: Open and read in all view content.
fn stage_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("stage_open")
}

/// `stage_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn stage_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    todo!("stage_read")
}

/// `stage_ops.request`: Handle a request for the selected line.
fn stage_request(view: V, request: Request, line: usize) -> Request {
    todo!("stage_request")
}

/// `stage_ops.select`: Select a line.
fn stage_select(view: V, line: usize) {
    todo!("stage_select")
}
