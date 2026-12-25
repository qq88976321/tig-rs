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

//! log.c / log.h — the log view.

use crate::diff::{diff_common_add_diff_stat, diff_common_edit, diff_common_reword, open_diff_view};
use crate::display::{display, view_is_displayed};
use crate::io::encoding_arg;
use crate::line::{get_line_type, LineType, LINE_COMMIT, LINE_DEFAULT, LINE_DIFF_START, LINE_DIFF_STAT};
use crate::options::{commit_order_arg, use_mailmap_arg};
use crate::pager::pager_common_read;
use crate::refdb::load_refs;
use crate::request::{Request, REQ_EDIT, REQ_ENTER, REQ_NONE, REQ_REFRESH};
use crate::string::{cstr, get_graph_indent, strcmp, string_copy_rev, string_copy_rev_from_commit_line, string_ncopy, strstr};
use crate::tig::SIZEOF_STR;
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode, SUCCESS};
use crate::view::*;
use crate::watch::{watch_register, WATCH_HEAD, WATCH_REFS};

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

#[inline]
fn log_copy_rev(view: V, line: usize) {
    let mut view = view;
    let text = box_text(view, line);

    string_copy_rev_from_commit_line(&mut view.ref_, text);
    view.env().blob.clear();
}

/// The file a diff stat line of the log view is about (the new name for a rename), copied
/// to `%(file)` so that the line can be edited; empty when the name was truncated by git
/// (".../name") and is not known.
#[cold]
#[inline(never)]
fn log_select_diff_stat(view: V, text: &[u8]) {
    let env = view.env();
    let text = &text[get_graph_indent(text)..];
    let name = match text.iter().rposition(|&c| c == b'|') {
        Some(pipe) => text[..pipe].trim_ascii(),
        None => b"",
    };

    env.file.clear();
    env.lineno = 0;

    if name.starts_with(b".../") {
        return;
    }

    let Some(arrow) = strstr(name, b" => ") else {
        string_ncopy(&mut env.file, SIZEOF_STR, name);
        return;
    };

    /* Renames: "old => new" or "common/{old => new}/common", either side of the braces
     * may be empty. */
    let open = name[..arrow].iter().rposition(|&c| c == b'{');
    let close = name[arrow..].iter().position(|&c| c == b'}').map(|pos| pos + arrow);
    let mut file = Vec::with_capacity(name.len());

    match (open, close) {
        (Some(open), Some(close)) => {
            let new = &name[arrow + 4..close];
            let mut suffix = &name[close + 1..];

            file.extend_from_slice(&name[..open]);
            file.extend_from_slice(new);
            if new.is_empty() && suffix.starts_with(b"/") {
                suffix = &suffix[1..];
            }
            file.extend_from_slice(suffix);
        }
        _ => file.extend_from_slice(&name[arrow + 4..]),
    }
    string_ncopy(&mut env.file, SIZEOF_STR, &file);
}

/// `log_ops.select`: Select a line.
fn log_select(view: V, line: usize) {
    let state = view.private::<LogState>();
    let last_lineno = state.last_lineno;
    let text = box_text(view, line);
    let lineno = view.line[line].lineno() as i32;

    if last_lineno == 0 || (last_lineno - lineno).abs() > 1 || (state.last_type == LINE_COMMIT && last_lineno > lineno) {
        let commit_line = find_prev_line_by_type(view, line, LINE_COMMIT);

        if let Some(commit_line) = commit_line {
            log_copy_rev(view, commit_line);
        }
    }

    if view.line[line].type_ == LINE_COMMIT && !view_has_flags(view, VIEW_NO_REF) {
        log_copy_rev(view, line);
    }
    string_copy_rev(&mut view.env().commit, &view.ref_);
    string_ncopy(&mut view.env().text, SIZEOF_STR, text);
    if view.line[line].type_ == LINE_DIFF_STAT {
        log_select_diff_stat(view, text);
    }
    state.last_lineno = lineno;
    state.last_type = view.line[line].type_;
}

/// `log_ops.open`: Open and read in all view content.
fn log_open(view: V, flags: OpenFlags) -> StatusCode {
    let mut view = view;
    let log_argv = argv![
        "git",
        "log",
        encoding_arg(),
        commit_order_arg(),
        use_mailmap_arg(),
        "%(logargs)",
        "%(cmdlineargs)",
        "%(revargs)",
        "--no-color",
        "--",
        "%(fileargs)"
    ];

    let code = begin_update(view, None, Some(&log_argv), flags | OPEN_WITH_STDERR);
    if code != SUCCESS {
        return code;
    }

    watch_register(&mut view.watch, WATCH_HEAD | WATCH_REFS);

    SUCCESS
}

/// `log_ops.request`: Handle a request for the selected line.
fn log_request(view: V, request: Request, line: usize) -> Request {
    let flags = if view_is_displayed(view) { OPEN_SPLIT } else { OPEN_DEFAULT };

    match request {
        REQ_REFRESH => {
            load_refs(true);
            refresh_view(view);
            REQ_NONE
        }

        REQ_EDIT => {
            if diff_common_reword(view, line) {
                return REQ_NONE;
            }
            diff_common_edit(view, request, line)
        }

        REQ_ENTER => {
            if display()[1].is_none_or(|other| strcmp(&other.vid, &view.ref_) != 0) {
                open_diff_view(Some(view), flags);
            }
            REQ_NONE
        }

        _ => request,
    }
}

/// `log_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn log_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    let mut view = view;
    let mut line: Option<usize> = None;
    let mut type_ = LINE_DEFAULT;
    let state = view.private::<LogState>();

    let Some(buf) = buf else {
        return true;
    };

    let data = cstr(buf);
    let commit = strstr(data, b"commit ");
    if let Some(commit) = commit {
        if get_graph_indent(data) == commit {
            state.graph_indent = commit;
        }
    }

    let mut len = data.len();
    if len >= state.graph_indent {
        type_ = get_line_type(&data[state.graph_indent..]);
        len -= state.graph_indent;
    }

    if type_ == LINE_COMMIT {
        state.commit_title_read = true;
    } else if state.commit_title_read && len < 1 {
        state.commit_title_read = false;
        state.after_commit_header = true;
    } else if (state.after_commit_header && len < 1) || type_ == LINE_DIFF_START {
        state.after_commit_header = false;
        state.reading_diff_stat = true;
    } else if state.reading_diff_stat {
        line = diff_common_add_diff_stat(view, data, state.graph_indent);
        if let Some(line) = line {
            if state.graph_indent != 0 {
                view.line[line].set_graph_indent(true);
            }
            return true;
        }
        state.reading_diff_stat = false;
    }

    if !pager_common_read(view, Some(data), type_, Some(&mut line)) {
        return false;
    }
    if let Some(line) = line {
        if state.graph_indent != 0 {
            view.line[line].set_graph_indent(true);
        }
    }
    true
}
