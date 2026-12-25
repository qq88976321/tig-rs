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

//! request.c / request.h — user requests.
//!
//! `enum request` is the `i32` newtype [`Request`] (requests share the number space with
//! curses key codes below `REQ_UNKNOWN` and with run-request ids above `REQ_RUN_REQUESTS`).
//! Constants exist both as `Request::ENTER` and `REQ_ENTER`; both can be used in `match`
//! patterns.  Numeric order is identical to C.  Tables generated from `include/tig/request.h`.

use crate::curses::KEY_MAX;
use crate::string::BString;
use crate::types::{enum_equals, enum_name};

/// `enum request`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
#[repr(transparent)]
pub struct Request(pub i32);

impl Default for Request {
    /// Zero, like a C `{0}` initialiser (not a valid request; group headers in `REQ_INFO`).
    fn default() -> Request {
        Request(0)
    }
}

impl Request {
    /// `REQ_UNKNOWN = KEY_MAX + 1`: offset all requests to avoid conflicts with ncurses getch values.
    pub const UNKNOWN: Request = Request(KEY_MAX + 1);
    pub const OFFSET: Request = Request(KEY_MAX + 2);
    /// Show main view
    pub const VIEW_MAIN: Request = Request(KEY_MAX + 3);
    /// Show diff view
    pub const VIEW_DIFF: Request = Request(KEY_MAX + 4);
    /// Show log view
    pub const VIEW_LOG: Request = Request(KEY_MAX + 5);
    /// Show reflog view
    pub const VIEW_REFLOG: Request = Request(KEY_MAX + 6);
    /// Show tree view
    pub const VIEW_TREE: Request = Request(KEY_MAX + 7);
    /// Show blob view
    pub const VIEW_BLOB: Request = Request(KEY_MAX + 8);
    /// Show blame view
    pub const VIEW_BLAME: Request = Request(KEY_MAX + 9);
    /// Show refs view
    pub const VIEW_REFS: Request = Request(KEY_MAX + 10);
    /// Show status view
    pub const VIEW_STATUS: Request = Request(KEY_MAX + 11);
    /// Show stage view
    pub const VIEW_STAGE: Request = Request(KEY_MAX + 12);
    /// Show stash view
    pub const VIEW_STASH: Request = Request(KEY_MAX + 13);
    /// Show grep view
    pub const VIEW_GREP: Request = Request(KEY_MAX + 14);
    /// Show pager view
    pub const VIEW_PAGER: Request = Request(KEY_MAX + 15);
    /// Show help view
    pub const VIEW_HELP: Request = Request(KEY_MAX + 16);
    /// Enter and open selected line
    pub const ENTER: Request = Request(KEY_MAX + 17);
    /// Go back to the previous view state
    pub const BACK: Request = Request(KEY_MAX + 18);
    /// Move to next
    pub const NEXT: Request = Request(KEY_MAX + 19);
    /// Move to previous
    pub const PREVIOUS: Request = Request(KEY_MAX + 20);
    /// Move to parent
    pub const PARENT: Request = Request(KEY_MAX + 21);
    /// Move focus to the next view
    pub const VIEW_NEXT: Request = Request(KEY_MAX + 22);
    /// Reload and refresh view
    pub const REFRESH: Request = Request(KEY_MAX + 23);
    /// Maximize the current view
    pub const MAXIMIZE: Request = Request(KEY_MAX + 24);
    /// Close the current view
    pub const VIEW_CLOSE: Request = Request(KEY_MAX + 25);
    /// Close the current view without quitting
    pub const VIEW_CLOSE_NO_QUIT: Request = Request(KEY_MAX + 26);
    /// Close all views and quit
    pub const QUIT: Request = Request(KEY_MAX + 27);
    /// Stage/unstage chunk or file changes
    pub const STATUS_UPDATE: Request = Request(KEY_MAX + 28);
    /// Revert chunk or file changes
    pub const STATUS_REVERT: Request = Request(KEY_MAX + 29);
    /// Merge file using external tool
    pub const STATUS_MERGE: Request = Request(KEY_MAX + 30);
    /// Stage/unstage single line
    pub const STAGE_UPDATE_LINE: Request = Request(KEY_MAX + 31);
    /// Stage/unstage part of a chunk
    pub const STAGE_UPDATE_PART: Request = Request(KEY_MAX + 32);
    /// Split current diff chunk
    pub const STAGE_SPLIT_CHUNK: Request = Request(KEY_MAX + 33);
    /// Move cursor one line up
    pub const MOVE_UP: Request = Request(KEY_MAX + 34);
    /// Move cursor one line down
    pub const MOVE_DOWN: Request = Request(KEY_MAX + 35);
    /// Move cursor one page up
    pub const MOVE_PAGE_UP: Request = Request(KEY_MAX + 36);
    /// Move cursor one page down
    pub const MOVE_PAGE_DOWN: Request = Request(KEY_MAX + 37);
    /// Move cursor half a page up
    pub const MOVE_HALF_PAGE_UP: Request = Request(KEY_MAX + 38);
    /// Move cursor half a page down
    pub const MOVE_HALF_PAGE_DOWN: Request = Request(KEY_MAX + 39);
    /// Move cursor to first line
    pub const MOVE_FIRST_LINE: Request = Request(KEY_MAX + 40);
    /// Move cursor to last line
    pub const MOVE_LAST_LINE: Request = Request(KEY_MAX + 41);
    /// Move cursor to next merge commit
    pub const MOVE_NEXT_MERGE: Request = Request(KEY_MAX + 42);
    /// Move cursor to previous merge commit
    pub const MOVE_PREV_MERGE: Request = Request(KEY_MAX + 43);
    /// Scroll one line up
    pub const SCROLL_LINE_UP: Request = Request(KEY_MAX + 44);
    /// Scroll one line down
    pub const SCROLL_LINE_DOWN: Request = Request(KEY_MAX + 45);
    /// Scroll one page up
    pub const SCROLL_PAGE_UP: Request = Request(KEY_MAX + 46);
    /// Scroll one page down
    pub const SCROLL_PAGE_DOWN: Request = Request(KEY_MAX + 47);
    /// Scroll half a page up
    pub const SCROLL_HALF_PAGE_UP: Request = Request(KEY_MAX + 48);
    /// Scroll half a page down
    pub const SCROLL_HALF_PAGE_DOWN: Request = Request(KEY_MAX + 49);
    /// Scroll to the first line columns
    pub const SCROLL_FIRST_COL: Request = Request(KEY_MAX + 50);
    /// Scroll two columns left
    pub const SCROLL_LEFT: Request = Request(KEY_MAX + 51);
    /// Scroll two columns right
    pub const SCROLL_RIGHT: Request = Request(KEY_MAX + 52);
    /// Search the view
    pub const SEARCH: Request = Request(KEY_MAX + 53);
    /// Search backwards in the view
    pub const SEARCH_BACK: Request = Request(KEY_MAX + 54);
    /// Find next search match
    pub const FIND_NEXT: Request = Request(KEY_MAX + 55);
    /// Find previous search match
    pub const FIND_PREV: Request = Request(KEY_MAX + 56);
    /// Open in editor
    pub const EDIT: Request = Request(KEY_MAX + 57);
    /// Open the prompt
    pub const PROMPT: Request = Request(KEY_MAX + 58);
    /// Open the options menu
    pub const OPTIONS: Request = Request(KEY_MAX + 59);
    /// Redraw the screen
    pub const SCREEN_REDRAW: Request = Request(KEY_MAX + 60);
    /// Stop all loading views
    pub const STOP_LOADING: Request = Request(KEY_MAX + 61);
    /// Show version information
    pub const SHOW_VERSION: Request = Request(KEY_MAX + 62);
    /// Do nothing
    pub const NONE: Request = Request(KEY_MAX + 63);
    /* Internal requests. */
    pub const SCROLL_WHEEL_DOWN: Request = Request(KEY_MAX + 64);
    pub const SCROLL_WHEEL_UP: Request = Request(KEY_MAX + 65);
    pub const MOVE_WHEEL_DOWN: Request = Request(KEY_MAX + 66);
    pub const MOVE_WHEEL_UP: Request = Request(KEY_MAX + 67);
    /// Start of the run request IDs.
    pub const RUN_REQUESTS: Request = Request(KEY_MAX + 68);
}

pub const REQ_UNKNOWN: Request = Request::UNKNOWN;
pub const REQ_OFFSET: Request = Request::OFFSET;
pub const REQ_VIEW_MAIN: Request = Request::VIEW_MAIN;
pub const REQ_VIEW_DIFF: Request = Request::VIEW_DIFF;
pub const REQ_VIEW_LOG: Request = Request::VIEW_LOG;
pub const REQ_VIEW_REFLOG: Request = Request::VIEW_REFLOG;
pub const REQ_VIEW_TREE: Request = Request::VIEW_TREE;
pub const REQ_VIEW_BLOB: Request = Request::VIEW_BLOB;
pub const REQ_VIEW_BLAME: Request = Request::VIEW_BLAME;
pub const REQ_VIEW_REFS: Request = Request::VIEW_REFS;
pub const REQ_VIEW_STATUS: Request = Request::VIEW_STATUS;
pub const REQ_VIEW_STAGE: Request = Request::VIEW_STAGE;
pub const REQ_VIEW_STASH: Request = Request::VIEW_STASH;
pub const REQ_VIEW_GREP: Request = Request::VIEW_GREP;
pub const REQ_VIEW_PAGER: Request = Request::VIEW_PAGER;
pub const REQ_VIEW_HELP: Request = Request::VIEW_HELP;
pub const REQ_ENTER: Request = Request::ENTER;
pub const REQ_BACK: Request = Request::BACK;
pub const REQ_NEXT: Request = Request::NEXT;
pub const REQ_PREVIOUS: Request = Request::PREVIOUS;
pub const REQ_PARENT: Request = Request::PARENT;
pub const REQ_VIEW_NEXT: Request = Request::VIEW_NEXT;
pub const REQ_REFRESH: Request = Request::REFRESH;
pub const REQ_MAXIMIZE: Request = Request::MAXIMIZE;
pub const REQ_VIEW_CLOSE: Request = Request::VIEW_CLOSE;
pub const REQ_VIEW_CLOSE_NO_QUIT: Request = Request::VIEW_CLOSE_NO_QUIT;
pub const REQ_QUIT: Request = Request::QUIT;
pub const REQ_STATUS_UPDATE: Request = Request::STATUS_UPDATE;
pub const REQ_STATUS_REVERT: Request = Request::STATUS_REVERT;
pub const REQ_STATUS_MERGE: Request = Request::STATUS_MERGE;
pub const REQ_STAGE_UPDATE_LINE: Request = Request::STAGE_UPDATE_LINE;
pub const REQ_STAGE_UPDATE_PART: Request = Request::STAGE_UPDATE_PART;
pub const REQ_STAGE_SPLIT_CHUNK: Request = Request::STAGE_SPLIT_CHUNK;
pub const REQ_MOVE_UP: Request = Request::MOVE_UP;
pub const REQ_MOVE_DOWN: Request = Request::MOVE_DOWN;
pub const REQ_MOVE_PAGE_UP: Request = Request::MOVE_PAGE_UP;
pub const REQ_MOVE_PAGE_DOWN: Request = Request::MOVE_PAGE_DOWN;
pub const REQ_MOVE_HALF_PAGE_UP: Request = Request::MOVE_HALF_PAGE_UP;
pub const REQ_MOVE_HALF_PAGE_DOWN: Request = Request::MOVE_HALF_PAGE_DOWN;
pub const REQ_MOVE_FIRST_LINE: Request = Request::MOVE_FIRST_LINE;
pub const REQ_MOVE_LAST_LINE: Request = Request::MOVE_LAST_LINE;
pub const REQ_MOVE_NEXT_MERGE: Request = Request::MOVE_NEXT_MERGE;
pub const REQ_MOVE_PREV_MERGE: Request = Request::MOVE_PREV_MERGE;
pub const REQ_SCROLL_LINE_UP: Request = Request::SCROLL_LINE_UP;
pub const REQ_SCROLL_LINE_DOWN: Request = Request::SCROLL_LINE_DOWN;
pub const REQ_SCROLL_PAGE_UP: Request = Request::SCROLL_PAGE_UP;
pub const REQ_SCROLL_PAGE_DOWN: Request = Request::SCROLL_PAGE_DOWN;
pub const REQ_SCROLL_HALF_PAGE_UP: Request = Request::SCROLL_HALF_PAGE_UP;
pub const REQ_SCROLL_HALF_PAGE_DOWN: Request = Request::SCROLL_HALF_PAGE_DOWN;
pub const REQ_SCROLL_FIRST_COL: Request = Request::SCROLL_FIRST_COL;
pub const REQ_SCROLL_LEFT: Request = Request::SCROLL_LEFT;
pub const REQ_SCROLL_RIGHT: Request = Request::SCROLL_RIGHT;
pub const REQ_SEARCH: Request = Request::SEARCH;
pub const REQ_SEARCH_BACK: Request = Request::SEARCH_BACK;
pub const REQ_FIND_NEXT: Request = Request::FIND_NEXT;
pub const REQ_FIND_PREV: Request = Request::FIND_PREV;
pub const REQ_EDIT: Request = Request::EDIT;
pub const REQ_PROMPT: Request = Request::PROMPT;
pub const REQ_OPTIONS: Request = Request::OPTIONS;
pub const REQ_SCREEN_REDRAW: Request = Request::SCREEN_REDRAW;
pub const REQ_STOP_LOADING: Request = Request::STOP_LOADING;
pub const REQ_SHOW_VERSION: Request = Request::SHOW_VERSION;
pub const REQ_NONE: Request = Request::NONE;
pub const REQ_SCROLL_WHEEL_DOWN: Request = Request::SCROLL_WHEEL_DOWN;
pub const REQ_SCROLL_WHEEL_UP: Request = Request::SCROLL_WHEEL_UP;
pub const REQ_MOVE_WHEEL_DOWN: Request = Request::MOVE_WHEEL_DOWN;
pub const REQ_MOVE_WHEEL_UP: Request = Request::MOVE_WHEEL_UP;
pub const REQ_RUN_REQUESTS: Request = Request::RUN_REQUESTS;

/// `req_info[]`: group headers have `request == Request(0)` and no name.
pub static REQ_INFO: [RequestInfo; 68] = [
    RequestInfo::group("View switching"),
    RequestInfo::new(Request::VIEW_MAIN, "VIEW_MAIN", "Show main view"),
    RequestInfo::new(Request::VIEW_DIFF, "VIEW_DIFF", "Show diff view"),
    RequestInfo::new(Request::VIEW_LOG, "VIEW_LOG", "Show log view"),
    RequestInfo::new(Request::VIEW_REFLOG, "VIEW_REFLOG", "Show reflog view"),
    RequestInfo::new(Request::VIEW_TREE, "VIEW_TREE", "Show tree view"),
    RequestInfo::new(Request::VIEW_BLOB, "VIEW_BLOB", "Show blob view"),
    RequestInfo::new(Request::VIEW_BLAME, "VIEW_BLAME", "Show blame view"),
    RequestInfo::new(Request::VIEW_REFS, "VIEW_REFS", "Show refs view"),
    RequestInfo::new(Request::VIEW_STATUS, "VIEW_STATUS", "Show status view"),
    RequestInfo::new(Request::VIEW_STAGE, "VIEW_STAGE", "Show stage view"),
    RequestInfo::new(Request::VIEW_STASH, "VIEW_STASH", "Show stash view"),
    RequestInfo::new(Request::VIEW_GREP, "VIEW_GREP", "Show grep view"),
    RequestInfo::new(Request::VIEW_PAGER, "VIEW_PAGER", "Show pager view"),
    RequestInfo::new(Request::VIEW_HELP, "VIEW_HELP", "Show help view"),
    RequestInfo::group("View manipulation"),
    RequestInfo::new(Request::ENTER, "ENTER", "Enter and open selected line"),
    RequestInfo::new(Request::BACK, "BACK", "Go back to the previous view state"),
    RequestInfo::new(Request::NEXT, "NEXT", "Move to next"),
    RequestInfo::new(Request::PREVIOUS, "PREVIOUS", "Move to previous"),
    RequestInfo::new(Request::PARENT, "PARENT", "Move to parent"),
    RequestInfo::new(Request::VIEW_NEXT, "VIEW_NEXT", "Move focus to the next view"),
    RequestInfo::new(Request::REFRESH, "REFRESH", "Reload and refresh view"),
    RequestInfo::new(Request::MAXIMIZE, "MAXIMIZE", "Maximize the current view"),
    RequestInfo::new(Request::VIEW_CLOSE, "VIEW_CLOSE", "Close the current view"),
    RequestInfo::new(Request::VIEW_CLOSE_NO_QUIT, "VIEW_CLOSE_NO_QUIT", "Close the current view without quitting"),
    RequestInfo::new(Request::QUIT, "QUIT", "Close all views and quit"),
    RequestInfo::group("View-specific actions"),
    RequestInfo::new(Request::STATUS_UPDATE, "STATUS_UPDATE", "Stage/unstage chunk or file changes"),
    RequestInfo::new(Request::STATUS_REVERT, "STATUS_REVERT", "Revert chunk or file changes"),
    RequestInfo::new(Request::STATUS_MERGE, "STATUS_MERGE", "Merge file using external tool"),
    RequestInfo::new(Request::STAGE_UPDATE_LINE, "STAGE_UPDATE_LINE", "Stage/unstage single line"),
    RequestInfo::new(Request::STAGE_UPDATE_PART, "STAGE_UPDATE_PART", "Stage/unstage part of a chunk"),
    RequestInfo::new(Request::STAGE_SPLIT_CHUNK, "STAGE_SPLIT_CHUNK", "Split current diff chunk"),
    RequestInfo::group("Cursor navigation"),
    RequestInfo::new(Request::MOVE_UP, "MOVE_UP", "Move cursor one line up"),
    RequestInfo::new(Request::MOVE_DOWN, "MOVE_DOWN", "Move cursor one line down"),
    RequestInfo::new(Request::MOVE_PAGE_UP, "MOVE_PAGE_UP", "Move cursor one page up"),
    RequestInfo::new(Request::MOVE_PAGE_DOWN, "MOVE_PAGE_DOWN", "Move cursor one page down"),
    RequestInfo::new(Request::MOVE_HALF_PAGE_UP, "MOVE_HALF_PAGE_UP", "Move cursor half a page up"),
    RequestInfo::new(Request::MOVE_HALF_PAGE_DOWN, "MOVE_HALF_PAGE_DOWN", "Move cursor half a page down"),
    RequestInfo::new(Request::MOVE_FIRST_LINE, "MOVE_FIRST_LINE", "Move cursor to first line"),
    RequestInfo::new(Request::MOVE_LAST_LINE, "MOVE_LAST_LINE", "Move cursor to last line"),
    RequestInfo::new(Request::MOVE_NEXT_MERGE, "MOVE_NEXT_MERGE", "Move cursor to next merge commit"),
    RequestInfo::new(Request::MOVE_PREV_MERGE, "MOVE_PREV_MERGE", "Move cursor to previous merge commit"),
    RequestInfo::group("Scrolling"),
    RequestInfo::new(Request::SCROLL_LINE_UP, "SCROLL_LINE_UP", "Scroll one line up"),
    RequestInfo::new(Request::SCROLL_LINE_DOWN, "SCROLL_LINE_DOWN", "Scroll one line down"),
    RequestInfo::new(Request::SCROLL_PAGE_UP, "SCROLL_PAGE_UP", "Scroll one page up"),
    RequestInfo::new(Request::SCROLL_PAGE_DOWN, "SCROLL_PAGE_DOWN", "Scroll one page down"),
    RequestInfo::new(Request::SCROLL_HALF_PAGE_UP, "SCROLL_HALF_PAGE_UP", "Scroll half a page up"),
    RequestInfo::new(Request::SCROLL_HALF_PAGE_DOWN, "SCROLL_HALF_PAGE_DOWN", "Scroll half a page down"),
    RequestInfo::new(Request::SCROLL_FIRST_COL, "SCROLL_FIRST_COL", "Scroll to the first line columns"),
    RequestInfo::new(Request::SCROLL_LEFT, "SCROLL_LEFT", "Scroll two columns left"),
    RequestInfo::new(Request::SCROLL_RIGHT, "SCROLL_RIGHT", "Scroll two columns right"),
    RequestInfo::group("Searching"),
    RequestInfo::new(Request::SEARCH, "SEARCH", "Search the view"),
    RequestInfo::new(Request::SEARCH_BACK, "SEARCH_BACK", "Search backwards in the view"),
    RequestInfo::new(Request::FIND_NEXT, "FIND_NEXT", "Find next search match"),
    RequestInfo::new(Request::FIND_PREV, "FIND_PREV", "Find previous search match"),
    RequestInfo::group("Misc"),
    RequestInfo::new(Request::EDIT, "EDIT", "Open in editor"),
    RequestInfo::new(Request::PROMPT, "PROMPT", "Open the prompt"),
    RequestInfo::new(Request::OPTIONS, "OPTIONS", "Open the options menu"),
    RequestInfo::new(Request::SCREEN_REDRAW, "SCREEN_REDRAW", "Redraw the screen"),
    RequestInfo::new(Request::STOP_LOADING, "STOP_LOADING", "Stop all loading views"),
    RequestInfo::new(Request::SHOW_VERSION, "SHOW_VERSION", "Show version information"),
    RequestInfo::new(Request::NONE, "NONE", "Do nothing"),
];

/// `struct request_info`.
#[derive(Clone, Copy, Debug)]
pub struct RequestInfo {
    pub request: Request,
    pub name: &'static str,
    pub namelen: usize,
    pub help: &'static str,
}

impl RequestInfo {
    const fn new(request: Request, name: &'static str, help: &'static str) -> RequestInfo {
        RequestInfo { request, name, namelen: name.len(), help }
    }
    const fn group(help: &'static str) -> RequestInfo {
        RequestInfo { request: Request(0), name: "", namelen: 0, help }
    }
}

/// C `get_request(name)`: `REQ_UNKNOWN` when no request has that name.
pub fn get_request(name: &[u8]) -> Request {
    for info in REQ_INFO.iter() {
        // NB: like C, an empty `name` matches the first group header and yields Request(0).
        if enum_equals(info.name.as_bytes(), name) {
            return info.request;
        }
    }
    REQ_UNKNOWN
}

/// C `get_request_name(request)` (owned; C returns a static buffer).
pub fn get_request_name(request: Request) -> BString {
    for info in REQ_INFO.iter() {
        if info.request == request {
            return enum_name(info.name);
        }
    }
    if request == REQ_UNKNOWN {
        b"unknown".to_vec()
    } else {
        b"run request".to_vec()
    }
}

/// C `foreach_request(visitor, data)`: `visitor(req_info, group)`; stops (returning false)
/// when the visitor returns false.
pub fn foreach_request(visitor: &mut dyn FnMut(&'static RequestInfo, &'static str) -> bool) -> bool {
    let mut group: &'static str = "";
    for info in REQ_INFO.iter() {
        if info.request.0 == 0 {
            group = info.help;
            continue;
        }
        if !visitor(info, group) {
            return false;
        }
    }
    true
}
