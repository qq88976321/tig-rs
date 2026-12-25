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

//! pager.c / pager.h — the pager view and the helpers shared by pager-like views.

use crate::diff::{diff_common_edit, diff_common_read, diff_done_highlight, diff_init_highlight, open_diff_view, DiffState};
use crate::display::{current_view, display, view_is_displayed};
use crate::keys::get_view_key;
use crate::line::{LineType, LINE_COMMIT, LINE_PP_REFS};
use crate::options::opt;
use crate::refdb::{get_ref_format, get_ref_list, ref_list_iter, refs_contain_tag};
use crate::request::{Request, REQ_EDIT, REQ_ENTER, REQ_NONE, REQ_PROMPT, REQ_SCROLL_LINE_DOWN};
use crate::string::{cstr, isalnum, strcmp, string_copy_rev, string_copy_rev_from_commit_line, string_ncopy, utf8_length, BString};
use crate::tig::{SIZEOF_REF, SIZEOF_STR};
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode, SUCCESS};
use crate::view::*;
use crate::watch::{watch_update, WATCH_EVENT_AFTER_COMMAND};

/*
 * Pager backend
 */

/// `pager_ops.get_column_data`: Extract the column data of a line.
pub fn pager_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    let box_ = line_box(view, line);

    column_data.text = Some(box_.text);
    column_data.box_ = Some(box_);
    true
}

fn add_pager_refs(view: V, commit_id: &[u8]) {
    /* C: `char buf[SIZEOF_STR]`; a static scratch buffer keeps this allocation free. */
    static BUF: Global<BString> = Global::new(Vec::new());
    let buf = BUF.get();
    let mut bufpos = 0;
    let mut sep = "Refs: ";

    let list = get_ref_list(commit_id);
    if list.is_none() {
        if view_has_flags(view, VIEW_ADD_DESCRIBE_REF) && refs_contain_tag() {
            add_line_text(view, sep.as_bytes(), LINE_PP_REFS);
        }
        return;
    }

    buf.clear();
    for ref_ in ref_list_iter(list) {
        let fmt = get_ref_format(&opt().reference_format, ref_);

        if strcmp(&fmt.start, b"hide:") == 0 && fmt.end.is_empty() {
            continue;
        }

        if !string_format_from!(*buf, SIZEOF_STR, &mut bufpos, "%s%s%s%s", sep, fmt.start, ref_.name(), fmt.end) {
            return;
        }
        sep = ", ";
    }

    if bufpos == 0 {
        return;
    }

    add_line_text(view, cstr(buf), LINE_PP_REFS);
}

#[inline(never)]
fn pager_wrap_line(view: V, data: &[u8], type_: LineType) -> Option<usize> {
    let mut view = view;
    let mut first_line = 0;
    let mut has_first_line = false;
    let mut data = cstr(data);
    let mut lineno = 0;

    while !data.is_empty() || !has_first_line {
        let mut width = 0;
        let mut trimmed = 0;
        let mut start = 0;
        let wrapped = first_line != 0;
        let linelen = utf8_length(data, &mut start, 0, &mut width, view.width as usize, &mut trimmed, wrapped, opt().tab_size);
        let data_start = &data[start..];

        let Some(line) = add_line_text_at_(view, view.lines(), data_start, linelen, type_, 1, wrapped) else {
            break;
        };
        if !has_first_line {
            first_line = view.lines() - 1;
            has_first_line = true;
        }

        if !wrapped {
            lineno = view.line[line].lineno();
        }

        view.line[line].set_wrapped(wrapped);
        view.line[line].set_lineno(lineno);

        data = &data_start[linelen..];
    }

    if has_first_line {
        Some(first_line)
    } else {
        None
    }
}

/// C `pager_common_read(view, data, type, &line)`: add `data` (`None`: C `NULL`, nothing to
/// add) as a line of `type_`, wrapping it if `wrap-lines` is on.  The index of the (first)
/// added line is stored in `line` if given.
pub fn pager_common_read(view: V, data: Option<&[u8]>, type_: LineType, line_ptr: Option<&mut Option<usize>>) -> bool {
    let Some(data) = data else {
        return true;
    };
    let data = cstr(data);

    let line = if opt().wrap_lines { pager_wrap_line(view, data, type_) } else { add_line_text(view, data, type_) };

    let Some(line) = line else {
        return false;
    };

    if let Some(line_ptr) = line_ptr {
        *line_ptr = Some(line);
    }

    if view.line[line].type_ == LINE_COMMIT && view_has_flags(view, VIEW_ADD_PAGER_REFS) {
        let mut data = data.get("commit ".len()..).unwrap_or(b"");

        while let [c, rest @ ..] = data {
            if isalnum(*c) {
                break;
            }
            data = rest;
        }
        add_pager_refs(view, data);
    }

    true
}

/// `pager_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn pager_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    if opt().pager_autoscroll && view.pos.offset.wrapping_add(view.height as usize) == view.lines().wrapping_sub(1) {
        do_scroll_view(view, 1);
    }

    let Some(buf) = buf else {
        if !diff_done_highlight(view.private::<DiffState>()) {
            if !force_stop {
                report!("Failed to run the diff-highlight program: %s", opt().diff_highlight);
            }
            return false;
        }

        /* Commands entered as :! are run in this view instead of through
         * open_external_viewer(), so notify repository watchers here. */
        if !view.argv.is_empty() {
            watch_update(WATCH_EVENT_AFTER_COMMAND);
        }

        return true;
    };

    diff_common_read(view, cstr(buf), view.private::<DiffState>())
}

/// `pager_ops.request`: Handle a request for the selected line.
pub fn pager_request(view: V, request: Request, line: usize) -> Request {
    let flags = if view_is_displayed(view) { OPEN_SPLIT } else { OPEN_DEFAULT };
    let mut split = false;

    if request == REQ_EDIT {
        return diff_common_edit(view, request, line);
    }

    if request != REQ_ENTER {
        return request;
    }

    if view.line[line].type_ == LINE_COMMIT && view_has_flags(view, VIEW_OPEN_DIFF) {
        open_diff_view(Some(view), flags);
        split = true;
    }

    /* Always scroll the view even if it was split. That way
     * you can use Enter to scroll through the log view and
     * split open each commit diff. */
    if Some(view) == display()[current_view()] || !opt().focus_child {
        scroll_view(view, REQ_SCROLL_LINE_DOWN);
    }

    /* FIXME: A minor workaround. Scrolling the view will call report_clear()
     * but if we are scrolling a non-current view this won't properly
     * update the view title. */
    if split {
        update_view_title(view);
    }

    REQ_NONE
}

/// `pager_ops.select`: Select a line.
pub fn pager_select(view: V, line: usize) {
    let mut view = view;
    let text = box_text(view, line);

    string_ncopy(&mut view.env().text, SIZEOF_STR, text);

    if view.line[line].type_ == LINE_COMMIT {
        string_copy_rev_from_commit_line(&mut view.env().commit, text);
        if !view_has_flags(view, VIEW_NO_REF) {
            let commit = &view.env().commit;
            string_copy_rev(&mut view.ref_, commit);
        }
    }
}

/// `pager_ops.open`: Open and read in all view content.
fn pager_open(view: V, flags: OpenFlags) -> StatusCode {
    if !open_from_stdin(flags) && view.lines() == 0 && !flags.has(OPEN_PREPARED) {
        return error!("No pager content, press %s to run command from prompt", get_view_key(view, REQ_PROMPT));
    }

    let code = begin_update_prepared(view, flags);
    if code != SUCCESS {
        return code;
    }

    diff_init_highlight(view, view.private::<DiffState>())
}

/// `pager_ops`
pub static PAGER_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::None,
    flags: ViewFlag(VIEW_OPEN_DIFF.0 | VIEW_NO_REF.0 | VIEW_NO_GIT_DIR.0),
    private_new: Some(new_private::<crate::diff::DiffState>),
    open: pager_open,
    read: Some(pager_read),
    draw: crate::draw::view_column_draw,
    request: pager_request,
    grep: crate::view::view_column_grep,
    select: pager_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(pager_get_column_data),
};

/// `DEFINE_VIEW(pager)`: `struct view pager_view`.
pub static PAGER_VIEW: Global<View> = Global::new(View::new("pager", &PAGER_OPS));

/// `&pager_view`
#[inline]
pub fn pager_view() -> V {
    V::from_global(&PAGER_VIEW)
}

/// `open_pager_view(prev, flags)`
#[inline]
pub fn open_pager_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, pager_view(), flags);
}

