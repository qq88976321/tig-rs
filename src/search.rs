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

//! search.c / search.h — searching in views.

use crate::argv::argv_env;
use crate::display::report_clear;
use crate::draw::redraw_view_from;
use crate::options::opt;
use crate::prompt::read_prompt;
use crate::prompt_history::HistoryKind;
use crate::request::{Request, REQ_FIND_NEXT, REQ_FIND_PREV, REQ_MOVE_NEXT_MERGE, REQ_MOVE_PREV_MERGE, REQ_SEARCH, REQ_SEARCH_BACK};
use crate::string::{cstr, strcmp, string_ncopy, to_cstring, utf8_string_contains_uppercase, BString};
use crate::tig::SIZEOF_STR;
use crate::types::IgnoreCase;
use crate::util::{get_status_message, StatusCode, ERROR_OUT_OF_MEMORY, SUCCESS};
use crate::line::{LINE_COMMIT, LINE_DIFF_CHUNK, LINE_DIFF_HEADER};
use crate::view::{select_view_line, select_view_line_at, view_has_line, ViewColumnData, V};

/// `regexec(regex, text, 0, NULL, 0) == 0` for a text that is not NUL terminated: the
/// range is passed through `REG_STARTEND` instead of `strlen()` (same matching, no copy).
#[inline]
fn regex_matches(regex: &libc::regex_t, text: &[u8]) -> bool {
    let mut pmatch = libc::regmatch_t { rm_so: 0, rm_eo: text.len() as libc::regoff_t };

    unsafe { libc::regexec(regex, text.as_ptr() as *const libc::c_char, 0, &mut pmatch, libc::REG_STARTEND) == 0 }
}

/// C `grep_text(view, text)`: does any of the strings match the view's search regex
/// (C: NULL terminated array of strings).
pub fn grep_text(view: V, text: &[&[u8]]) -> bool {
    let Some(regex) = view.get().regex.as_deref() else {
        return false;
    };

    for text in text {
        let text = cstr(text);

        if !text.is_empty() && regex_matches(regex, text) {
            return true;
        }
    }
    false
}

fn find_matches(mut view: V) -> bool {
    /* Note, lineno is unsigned long so will wrap around in which case it
     * will become bigger than view->lines. */
    let mut lineno = 0;
    while lineno < view.lines() {
        let search_result = (view.ops.grep)(view, lineno);

        view.line[lineno].set_search_result(search_result);

        if search_result {
            view.matched_line.push(lineno as u32);
        }
        lineno += 1;
    }

    /* Clear and show highlighted results. */
    redraw_view_from(view, 0);

    true
}

fn setup_and_find_next(mut view: V, request: Request) -> StatusCode {
    let mut regex_flags = if opt().ignore_case == IgnoreCase::YES { libc::REG_ICASE } else { 0 };

    if opt().ignore_case == IgnoreCase::SMART_CASE && !utf8_string_contains_uppercase(cstr(&view.env().search)) {
        regex_flags |= libc::REG_ICASE;
    }

    if view.regex.is_none() {
        view.regex = Some(Box::new(unsafe { std::mem::zeroed() }));
    }

    if !cstr(&view.grep).is_empty() {
        if let Some(regex) = view.regex.as_deref_mut() {
            unsafe { libc::regfree(regex) };
        }
        view.grep.clear();
    }

    let pattern = to_cstring(&view.env().search);
    let regex: *mut libc::regex_t = &mut **view.regex.as_mut().unwrap();
    let regex_err = unsafe { libc::regcomp(regex, pattern.as_ptr(), libc::REG_EXTENDED | regex_flags) };

    if regex_err != 0 {
        let mut buf = [0u8; SIZEOF_STR];
        buf[.."unknown error".len()].copy_from_slice(b"unknown error");

        /* Clear highlighted results. */
        redraw_view_from(view, 0);

        unsafe { libc::regerror(regex_err, regex, buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
        return error!("Search failed: %s", cstr(&buf));
    }

    let search = std::mem::take(&mut view.env().search);
    string_ncopy(&mut view.grep, SIZEOF_STR, &search);
    view.env().search = search;

    reset_search(view);

    find_next_match(view, request)
}

/// C `find_next_match_line()`; false where C returns `-1` (no match line).
/// Select a matching diff chunk header (the `@` binding searches for them) and scroll as
/// far as needed to show the whole chunk or, when it is higher than the view, to put its
/// header on the first line.
#[inline(never)]
fn select_diff_chunk_line(view: V, lineno: usize) {
    let height = view.height.max(0) as usize;
    let mut end = lineno + 1;
    let mut offset = view.pos.offset;

    while view_has_line(view, end) && !matches!(view.line[end].type_, LINE_DIFF_CHUNK | LINE_DIFF_HEADER | LINE_COMMIT) {
        end += 1;
    }

    /* The offset select_view_line() would end up with. */
    if offset > lineno || offset.wrapping_add(height) <= lineno {
        offset = lineno.saturating_sub(height / 2);
    }

    if end > offset + height {
        offset = lineno.min(end - height);
    }

    select_view_line_at(view, offset, lineno);
}

fn find_next_match_line(view: V, direction: i32, wrapped: bool) -> bool {
    /* Note, `i` is unsigned and will wrap around in which case it
     * will become bigger than view->matched_lines. */
    let matched_lines = view.matched_line.len();
    let mut i: usize = if direction > 0 { 0 } else { matched_lines.wrapping_sub(1) };

    while i < matched_lines {
        let lineno = view.matched_line[i] as usize;
        let skip = if direction > 0 {
            (!wrapped && lineno <= view.pos.lineno) || (wrapped && lineno > view.pos.lineno)
        } else {
            (!wrapped && lineno >= view.pos.lineno) || (wrapped && lineno < view.pos.lineno)
        };

        if !skip {
            /* The chunk search of the default `@` binding (`:/^@@`). */
            if view.line[lineno].type_ == LINE_DIFF_CHUNK && view.grep.starts_with(b"^@@") {
                select_diff_chunk_line(view, lineno);
            } else {
                select_view_line(view, lineno);
            }
            success!("Line %zu matches '%s' (%zu of %zu)", lineno + 1, view.grep, i + 1, view.matched_line.len());
            return true;
        }
        i = i.wrapping_add(direction as isize as usize);
    }

    false
}

fn find_next_match(view: V, request: Request) -> StatusCode {
    if cstr(&view.grep).is_empty() || strcmp(&view.grep, &view.env().search) != 0 {
        if cstr(&view.env().search).is_empty() {
            return success!("No previous search");
        }
        return setup_and_find_next(view, request);
    }

    let direction = if request == REQ_SEARCH || request == REQ_FIND_NEXT {
        1
    } else if request == REQ_SEARCH_BACK || request == REQ_FIND_PREV {
        -1
    } else {
        return error!("Unknown search request");
    };

    if view.matched_line.is_empty() && !find_matches(view) {
        return ERROR_OUT_OF_MEMORY;
    }

    let mut found = find_next_match_line(view, direction, false);
    if !found && opt().wrap_search {
        found = find_next_match_line(view, direction, true);
    }

    if found {
        SUCCESS
    } else {
        success!("No match found for '%s'", view.grep)
    }
}

#[inline(never)]
pub fn find_next(view: V, request: Request) {
    let code = find_next_match(view, request);

    report!("%s", get_status_message(code));
}

fn find_next_merge_line(view: V, direction: i32, wrapped: bool) -> StatusCode {
    let lines = view.lines();
    let max: usize = if wrapped {
        lines
    } else if direction > 0 {
        lines.wrapping_sub(view.pos.lineno)
    } else {
        view.pos.lineno.wrapping_add(1)
    };

    let mut dist = direction;
    while (dist.unsigned_abs() as usize) < max {
        let mut lineno = (view.pos.lineno as i64).wrapping_add(dist as i64);
        if lineno < 0 {
            lineno += lines as i64;
        } else if lineno >= lines as i64 {
            lineno -= lines as i64;
        }
        dist += direction;

        let lineno = lineno as usize;
        let mut column_data = ViewColumnData::new();

        if lineno >= lines {
            continue;
        }

        if !view.ops.get_column_data.is_some_and(|get_column_data| get_column_data(view, lineno, &mut column_data)) {
            continue;
        }

        if let Some(graph) = column_data.graph {
            /* C: `column_data.graph->is_merge(&commit->graph)`. */
            if !column_data.graph_canvas.is_some_and(|canvas| graph.is_merge(&canvas)) {
                continue;
            }
        }

        select_view_line(view, lineno);
        return SUCCESS;
    }

    success!("No merge commit found")
}

fn find_next_merge(view: V, request: Request) -> StatusCode {
    if request == REQ_MOVE_NEXT_MERGE {
        find_next_merge_line(view, 1, opt().wrap_search)
    } else if request == REQ_MOVE_PREV_MERGE {
        find_next_merge_line(view, -1, opt().wrap_search)
    } else {
        error!("Invalid request searching for next merge")
    }
}

#[cold]
#[inline(never)]
pub fn find_merge(view: V, request: Request) {
    let code = find_next_merge(view, request);

    report!("%s", get_status_message(code));
}

pub fn reset_search(mut view: V) {
    view.matched_line.clear();
}

#[inline(never)]
pub fn search_view(view: V, request: Request) {
    let prompt: &[u8] = if request == REQ_SEARCH { b"/" } else { b"?" };
    let search = read_prompt(prompt, HistoryKind::Search);

    match search {
        Some(search) if !cstr(&search).is_empty() => {
            string_ncopy(&mut argv_env().search, SIZEOF_STR, &search);
            let code = setup_and_find_next(view, request);
            report!("%s", get_status_message(code));
        }
        Some(_) if !cstr(&argv_env().search).is_empty() => {
            find_next(view, request);
        }
        _ => {
            report_clear();
        }
    }
}
