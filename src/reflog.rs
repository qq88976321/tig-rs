// Copyright (c) 2006-2026 Jonas Fonseca <jonas.fonseca@gmail.com>
// Modified: ported from C to Rust for tig-rs by qq88976321, 2026-12-25.
//
// This program is free software; you can redistribute it and/or
// modify it under the terms of the GNU General Public License as
// published by the Free Software Foundation; either version 2 of
// the License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.

//! reflog.c / reflog.h — the reflog view (rows and state are those of the main view).

use crate::argv::argv_format;
use crate::display::view_is_displayed;
use crate::io::encoding_arg;
use crate::main_view::{main_commit, main_request, main_view, open_main_view, MainState};
use crate::options::{commit_order_arg, log_custom_pretty_arg, opt, show_notes_arg};
use crate::request::{Request, REQ_ENTER, REQ_NONE};
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::watch::{watch_register, WATCH_HEAD, WATCH_REFS};

/// `reflog_ops`
pub static REFLOG_OPS: ViewOps = ViewOps {
    type_: "reference",
    id: OpsId::Head,
    flags: ViewFlag(VIEW_LOG_LIKE.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<crate::main_view::MainState>),
    open: reflog_open,
    read: Some(crate::main_view::main_read),
    draw: crate::draw::view_column_draw,
    request: reflog_request,
    grep: crate::view::view_column_grep,
    select: crate::main_view::main_select,
    done: Some(crate::main_view::main_done),
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::COMMIT_TITLE) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER),
    get_column_data: Some(crate::main_view::main_get_column_data),
};

/// `DEFINE_VIEW(reflog)`: `struct view reflog_view`.
pub static REFLOG_VIEW: Global<View> = Global::new(View::new("reflog", &REFLOG_OPS));

/// `&reflog_view`
#[inline]
pub fn reflog_view() -> V {
    V::from_global(&REFLOG_VIEW)
}

/// `open_reflog_view(prev, flags)`
#[inline]
pub fn open_reflog_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, reflog_view(), flags);
}

/// `reflog_ops.open`: Open and read in all view content.
fn reflog_open(view: V, flags: OpenFlags) -> StatusCode {
    let mut view = view;
    let reflog_argv =
        argv!["git", "reflog", "show", encoding_arg(), "%(cmdlineargs)", "%(revargs)", "--no-color", "--pretty=raw"];

    if is_initial_view(view) && !opt().file_args.is_null() {
        die!("No revisions match the given arguments.");
    }

    view.private::<MainState>().with_graph = false;
    watch_register(&mut view.watch, WATCH_HEAD | WATCH_REFS);
    begin_update(view, None, Some(&reflog_argv), flags)
}

/// `reflog_ops.request`: Handle a request for the selected line.
fn reflog_request(view: V, request: Request, line: usize) -> Request {
    match request {
        REQ_ENTER => {
            let commit_id = main_commit(view, line).id;
            let main_argv = GIT_MAIN_LOG!(
                encoding_arg(),
                commit_order_arg(),
                "%(mainargs)",
                "",
                &commit_id,
                "",
                show_notes_arg(),
                log_custom_pretty_arg()
            );
            let flags = if view_is_displayed(view) { OPEN_SPLIT } else { OPEN_DEFAULT };
            let mut main = main_view();

            if !argv_format(main.env(), &mut main.argv, &main_argv, 0) {
                report!("Failed to format argument");
            } else {
                open_main_view(Some(view), flags | OPEN_PREPARED);
            }
            REQ_NONE
        }

        _ => main_request(view, request, line),
    }
}
