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

//! stash.c / stash.h — the stash view (rows and state are those of the main view).

use crate::argv::{argv_append, argv_append_array, argv_format, Argv, DIFF_ARGS};
use crate::diff::{diff_view, open_diff_view};
use crate::display::view_is_displayed;
use crate::io::encoding_arg;
use crate::main_view::{main_request, main_select, MainState};
use crate::options::{diff_context_arg, ignore_space_arg, opt, word_diff_arg};
use crate::repo::repo;
use crate::request::{Request, REQ_ENTER, REQ_NONE, REQ_VIEW_DIFF};
use crate::string::{cstr, strcmp, string_ncopy};
use crate::tig::{SIZEOF_REF, SIZEOF_STR};
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode, ERROR_OUT_OF_MEMORY};
use crate::view::*;
use crate::watch::{watch_register, WATCH_STASH};

/// `stash_ops`
pub static STASH_OPS: ViewOps = ViewOps {
    type_: "stash",
    id: OpsId::None,
    flags: ViewFlag(VIEW_SEND_CHILD_ENTER.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<crate::main_view::MainState>),
    open: stash_open,
    read: Some(crate::main_view::main_read),
    draw: crate::draw::view_column_draw,
    request: stash_request,
    grep: crate::view::view_column_grep,
    select: stash_select,
    done: Some(crate::main_view::main_done),
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMIT_TITLE) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER),
    get_column_data: Some(crate::main_view::main_get_column_data),
};

/// `DEFINE_VIEW(stash)`: `struct view stash_view`.
pub static STASH_VIEW: Global<View> = Global::new(View::new("stash", &STASH_OPS));

/// `&stash_view`
#[inline]
pub fn stash_view() -> V {
    V::from_global(&STASH_VIEW)
}

/// `open_stash_view(prev, flags)`
#[inline]
pub fn open_stash_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, stash_view(), flags);
}

/// `stash_ops.open`: Open and read in all view content.
fn stash_open(view: V, flags: OpenFlags) -> StatusCode {
    let mut view = view;
    let stash_argv = argv!["git", "stash", "list", encoding_arg(), "--no-color", "--pretty=raw"];
    let mut argv = Argv::new();

    if !(repo().is_inside_work_tree || !repo().worktree.is_empty()) {
        return error!("The stash view requires a working tree");
    }

    /* git stash list only works well with commit limiting options,
     * so filter --all, --branches, --remotes and revisions from
     * %(revargs). */
    if !argv_append_array(&mut argv, &stash_argv) {
        return ERROR_OUT_OF_MEMORY;
    }
    for arg in opt().rev_args.iter() {
        if arg.first() == Some(&b'-') && strcmp(arg, b"--all") != 0 && strcmp(arg, b"--branches") != 0 && strcmp(arg, b"--remotes") != 0 {
            argv_append(&mut argv, arg);
        }
    }

    view.private::<MainState>().with_graph = false;
    watch_register(&mut view.watch, WATCH_STASH);
    begin_update(view, None, Some(&argv), flags | OPEN_RELOAD)
}

/// `stash_ops.select`: Select a line.
fn stash_select(view: V, line: usize) {
    let mut view = view;

    main_select(view, line);

    /* C: `assert(state->reflogs >= line->lineno)`, compiled out by NDEBUG. */
    let state = view.private::<MainState>();
    let lineno = view.line[line].lineno() as usize;
    let reflog: &[u8] = match state.reflog.get(lineno.wrapping_sub(1)) {
        Some(reflog) => cstr(reflog),
        None => b"",
    };

    string_ncopy(&mut view.env().stash, SIZEOF_STR, reflog.get("refs/".len()..).unwrap_or(b""));
    let stash = &view.env().stash;
    string_ncopy(&mut view.ref_, SIZEOF_REF, stash);
    view.env().blob.clear();
}

/// `stash_ops.request`: Handle a request for the selected line.
fn stash_request(view: V, request: Request, line: usize) -> Request {
    let flags = if view_is_displayed(view) && request != REQ_VIEW_DIFF { OPEN_SPLIT } else { OPEN_DEFAULT };
    let mut diff = diff_view();

    match request {
        REQ_VIEW_DIFF | REQ_ENTER => {
            if !view_is_displayed(diff) || strcmp(&view.env().stash, &diff.ref_) != 0 {
                let diff_argv = argv![
                    "git",
                    "stash",
                    "show",
                    encoding_arg(),
                    "--pretty=fuller",
                    "--patch-with-stat",
                    diff_context_arg(),
                    ignore_space_arg(),
                    word_diff_arg(),
                    DIFF_ARGS,
                    "%(cmdlineargs)",
                    "--no-color",
                    "%(stash)"
                ];

                if !argv_format(diff.env(), &mut diff.argv, &diff_argv, 0) {
                    report!("Failed to format argument");
                } else {
                    open_diff_view(Some(view), flags | OPEN_PREPARED);
                }
            }
            REQ_NONE
        }

        _ => main_request(view, request, line),
    }
}
