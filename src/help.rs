//! help.c / help.h — the help view.

use crate::request::Request;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::keys::update_keymap_visibility;

/// `struct help_state`: the help view's private state.
#[derive(Debug, Default)]
pub struct HelpState {
    pub keys_width: i32,
    pub name_width: i32,
}

/// `help_ops`
pub static HELP_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::None,
    flags: ViewFlag(VIEW_NO_GIT_DIR.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<HelpState>),
    open: help_open,
    read: None,
    draw: help_draw,
    request: help_request,
    grep: help_grep,
    select: help_select,
    done: None,
    column_bits: 0,
    get_column_data: None,
};

/// `DEFINE_VIEW(help)`: `struct view help_view`.
pub static HELP_VIEW: Global<View> = Global::new(View::new("help", &HELP_OPS));

/// `&help_view`
#[inline]
pub fn help_view() -> V {
    V::from_global(&HELP_VIEW)
}

/// `open_help_view(prev, flags)`
pub fn open_help_view(prev: Option<V>, mut flags: OpenFlags) {
    let prev_view = prev.expect("open_help_view: no previous view");
    if update_keymap_visibility(prev_view.name.as_bytes()) {
        flags |= OPEN_RELOAD;
    }
    open_view(prev, help_view(), flags);
}

/// `help_ops.open`: Open and read in all view content.
fn help_open(view: V, flags: OpenFlags) -> StatusCode {
    todo!("help_open")
}

/// `help_ops.draw`: Draw one line.
fn help_draw(view: V, line: usize, lineno: u32) -> bool {
    todo!("help_draw")
}

/// `help_ops.request`: Handle a request for the selected line.
fn help_request(view: V, request: Request, line: usize) -> Request {
    todo!("help_request")
}

/// `help_ops.grep`: Search for the view regex in a line.
fn help_grep(view: V, line: usize) -> bool {
    todo!("help_grep")
}

/// `help_ops.select`: Select a line.
fn help_select(view: V, line: usize) {
    todo!("help_select")
}
