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

//! main.c / main.h — the main (commit log) view; its row type and read/select functions are
//! shared with the reflog and stash views.

use crate::argv::{argv_append, argv_parse_rev_flag, RevFlags};
use crate::commit_graph_cache::update_commit_graph_cache;
use crate::diff::{diff_view, open_diff_view};
use crate::display::{display, view_is_displayed};
use crate::draw::redraw_view;
use crate::graph::{init_graph, Graph, GraphCanvas};
use crate::io::{encoding_arg, io_memchr};
use crate::line::{
    get_line_type, LineType, LINE_AUTHOR, LINE_COMMIT, LINE_COMMITTER, LINE_MAIN_ANNOTATED, LINE_MAIN_COMMIT, LINE_PARENT, LINE_PP_REFLOG,
    LINE_PP_REFLOGMSG, LINE_STAT_STAGED, LINE_STAT_UNSTAGED, LINE_STAT_UNTRACKED,
};
use crate::options::{commit_order_arg_with_graph, log_custom_pretty_arg, opt, opt_log_follow, show_notes_arg};
use crate::parse::{ident_deref, ident_ref, parse_author_line, IdentRef};
use crate::refdb::{get_ref_list, is_head_commit, load_refs, ref_update_env, Ref};
use crate::repo::{index_diff, null_id, repo, repo_sizeof_rev, IndexDiff};
use crate::request::{
    Request, REQ_BACK, REQ_ENTER, REQ_MOVE_NEXT_MERGE, REQ_MOVE_PREV_MERGE, REQ_NONE, REQ_PARENT, REQ_REFRESH, REQ_VIEW_BLAME, REQ_VIEW_DIFF,
    REQ_VIEW_STAGE,
};
use crate::search::find_merge;
use crate::stage::open_stage_view;
use crate::status::{open_status_view, status_stage_info};
use crate::string::{cstr, isalnum, iscntrl, isspace, memchr, strcmp, string_copy_rev, string_expand, string_ncopy, string_rev_is_null, strncmp, BString, Rev};
use crate::tig::{SIZEOF_REF, SIZEOF_REV, SIZEOF_STR};
use crate::types::{CommitOrder, GraphDisplay, ViewColumnType};
use crate::util::{detach, time_now, unknown_ident, Global, Ident, StatusCode, Time, Timezone, ERROR_OUT_OF_MEMORY, SUCCESS};
use crate::view::*;
use crate::watch::{
    watch_apply, watch_register, WATCH_HEAD, WATCH_INDEX, WATCH_INDEX_STAGED_NO, WATCH_INDEX_STAGED_YES, WATCH_INDEX_UNSTAGED_NO,
    WATCH_INDEX_UNSTAGED_YES, WATCH_INDEX_UNTRACKED_NO, WATCH_INDEX_UNTRACKED_YES, WATCH_NONE, WATCH_REFS,
};

/// `struct commit`: a commit of the main, reflog and stash views in its working form.  The
/// rows of the view hold the compact [`CommitRow`]; [`main_commit`] reads one back.
#[derive(Clone, Copy, Debug, Default)]
pub struct Commit {
    /// SHA1 ID.
    pub id: Rev,
    /// Author of the commit.
    pub author: Option<&'static Ident>,
    /// Date from the author ident.
    pub author_time: Time,
    /// Committer.
    pub committer: Option<&'static Ident>,
    /// Date from the committer ident.
    pub commit_time: Time,
    /// Ancestry chain graphics.
    pub graph: GraphCanvas,
    /// First line of the commit message (C: `char title[1]` flexible member): text in the
    /// row store arena, `view.rows::<CommitRow>().text(commit.title)`.
    pub title: TextRef,
}

/// A commit id in 21 bytes: the full 40 digit lower case hex id (what git prints) as 20
/// binary bytes, anything else -- abbreviated or otherwise unusual ids of data that does not
/// come straight from `git log` -- verbatim, inline up to 20 bytes or in the row text arena.
/// An id longer than 40 bytes (SHA-256) is already interned by its [`Rev`]: the address of
/// the interned bytes is kept.  Every id reads back exactly as it was stored.
#[derive(Clone, Copy)]
#[repr(C)]
struct PackedRev {
    /// `0..=20`: that many verbatim bytes; [`PACKED_REV_HEX`]; [`PACKED_REV_TEXT`].
    kind: u8,
    bytes: [u8; 20],
}

/// 40 lower case hex digits, stored as 20 bytes.
const PACKED_REV_HEX: u8 = 21;
/// Verbatim in the text arena: offset (`u32`, native endian) in `bytes[..4]`, length in `bytes[4]`.
const PACKED_REV_TEXT: u8 = 22;
/// A long [`Rev`]: address of the interned bytes (native endian) in `bytes[..8]`, length in `bytes[8]`.
const PACKED_REV_LONG: u8 = 23;
/// Length of a full SHA-1 id.
const SHA1_HEX: usize = 40;
const _: () = assert!(std::mem::size_of::<usize>() <= 8);

#[inline]
fn hex_value(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => 0xff,
    }
}

impl PackedRev {
    fn pack(rev: &Rev, store: &mut RowStore<CommitRow>) -> PackedRev {
        let mut packed = PackedRev { kind: 0, bytes: [0; 20] };
        let id = rev.as_bytes();

        if id.len() == SHA1_HEX {
            let mut bad = 0u8;

            for (byte, pair) in packed.bytes.iter_mut().zip(id.chunks_exact(2)) {
                let (high, low) = (hex_value(pair[0]), hex_value(pair[1]));

                bad |= high | low;
                *byte = (high << 4) | (low & 0xf);
            }
            if bad & 0xf0 == 0 {
                packed.kind = PACKED_REV_HEX;
                return packed;
            }
            packed.bytes = [0; 20];
        }

        if id.len() <= 20 {
            packed.kind = id.len() as u8;
            packed.bytes[..id.len()].copy_from_slice(id);
        } else if rev.is_long() {
            let text = rev.long_bytes();

            packed.kind = PACKED_REV_LONG;
            packed.bytes[..std::mem::size_of::<usize>()].copy_from_slice(&(text.as_ptr() as usize).to_ne_bytes());
            packed.bytes[8] = text.len() as u8;
        } else {
            let text = store.add_text(id);

            packed.kind = PACKED_REV_TEXT;
            packed.bytes[..4].copy_from_slice(&text.offset.to_ne_bytes());
            packed.bytes[4] = text.len as u8;
        }
        packed
    }

    fn unpack(&self, store: &RowStore<CommitRow>) -> Rev {
        const HEX: &[u8; 16] = b"0123456789abcdef";

        match self.kind {
            PACKED_REV_HEX => {
                let mut id = [0u8; SHA1_HEX];

                for (pair, byte) in id.chunks_exact_mut(2).zip(self.bytes.iter()) {
                    pair[0] = HEX[(byte >> 4) as usize];
                    pair[1] = HEX[(byte & 0xf) as usize];
                }
                Rev::from_bytes(&id)
            }
            PACKED_REV_TEXT => {
                let offset = u32::from_ne_bytes([self.bytes[0], self.bytes[1], self.bytes[2], self.bytes[3]]);

                Rev::from_bytes(store.text(TextRef { offset, len: self.bytes[4] as u32 }))
            }
            PACKED_REV_LONG => {
                let mut addr = [0u8; std::mem::size_of::<usize>()];

                addr.copy_from_slice(&self.bytes[..std::mem::size_of::<usize>()]);
                // SAFETY: address and length of the interned bytes of a long `Rev`, which
                // are never freed.
                Rev::from_long_bytes(unsafe { std::slice::from_raw_parts(usize::from_ne_bytes(addr) as *const u8, self.bytes[8] as usize) })
            }
            len => Rev::from_bytes(&self.bytes[..(len as usize).min(20)]),
        }
    }
}

/// The stored form of a [`Commit`]: the row type of the main, reflog and stash views
/// (`view.rows::<CommitRow>()`).  68 bytes instead of the 112 of the working form; read a
/// row back with [`main_commit`].
#[derive(Clone, Copy)]
#[repr(C, packed(4))]
pub struct CommitRow {
    author_sec: i64,
    commit_sec: i64,
    author_tz: i32,
    commit_tz: i32,
    author: IdentRef,
    committer: IdentRef,
    graph: GraphCanvas,
    title_offset: u32,
    title_len: u16,
    id: PackedRev,
}

const _: () = assert!(std::mem::size_of::<CommitRow>() == 68);

impl CommitRow {
    /// `commit.title` must already be in the text arena of `store`.
    fn pack(commit: &Commit, store: &mut RowStore<CommitRow>) -> CommitRow {
        debug_assert!(commit.title.len <= u16::MAX as u32);
        CommitRow {
            author_sec: commit.author_time.sec as i64,
            commit_sec: commit.commit_time.sec as i64,
            author_tz: commit.author_time.tz,
            commit_tz: commit.commit_time.tz,
            author: ident_ref(commit.author),
            committer: ident_ref(commit.committer),
            graph: commit.graph,
            title_offset: commit.title.offset,
            title_len: commit.title.len as u16,
            id: PackedRev::pack(&commit.id, store),
        }
    }

    fn unpack(&self, store: &RowStore<CommitRow>) -> Commit {
        Commit {
            id: self.id.unpack(store),
            author: ident_deref(self.author),
            author_time: Time { sec: self.author_sec as libc::time_t, tz: self.author_tz },
            committer: ident_deref(self.committer),
            commit_time: Time { sec: self.commit_sec as libc::time_t, tz: self.commit_tz },
            graph: self.graph,
            title: TextRef { offset: self.title_offset, len: self.title_len as u32 },
        }
    }
}

/// The commit of line `line` of a main, reflog or stash view (C: `line->data`), by value.
#[inline]
pub fn main_commit(view: V, line: usize) -> Commit {
    let store = view.rows::<CommitRow>();

    store.rows[view.line[line].data as usize].unpack(store)
}

/// `struct main_state`: private state of the main, reflog and stash views.
#[derive(Default)]
pub struct MainState {
    pub graph: Option<Box<Graph>>,
    pub current: Commit,
    /// `char **reflog` + `reflogs`
    pub reflog: Vec<BString>,
    pub reflog_width: i32,
    /// `char reflogmsg[SIZEOF_STR / 2]`
    pub reflogmsg: BString,
    pub goto_line_type: LineType,
    pub in_header: bool,
    pub with_graph: bool,
    pub first_parent: bool,
    pub add_changes_staged: bool,
    pub add_changes_unstaged: bool,
    pub add_changes_untracked: bool,
    pub has_notes: bool,
    /// Not in C: the line `main_add_commit()` is adding right now and its commit, so that
    /// the column width update does not have to unpack the row it was just packed into.
    adding: Option<(usize, Commit)>,
}

/*
 * Main view backend
 */

/// `static struct view_history main_view_history = { sizeof(unsigned long) }`.
static MAIN_VIEW_HISTORY: Global<ViewHistory<usize>> = Global::new(ViewHistory::new());

/// Scratch buffer of `main_add_commit()` (C: `char buf[SIZEOF_STR / 2]` on the stack).
static TITLE_BUF: Global<BString> = Global::new(Vec::new());

/// C `main_status_exists(view, type)`.
pub fn main_status_exists(view: V, type_: LineType) -> bool {
    refresh_view(view);

    let state = view.private::<MainState>();
    state.goto_line_type = type_;
    if type_ == LINE_STAT_STAGED && state.add_changes_staged {
        return true;
    }
    if type_ == LINE_STAT_UNSTAGED && state.add_changes_unstaged {
        return true;
    }
    if type_ == LINE_STAT_UNTRACKED && state.add_changes_untracked {
        return true;
    }

    false
}

/// C `main_register_commit(view, commit, ids, is_boundary)`.  `ids` is the C string at the
/// commit id of the `commit ` line (the id followed by the parents).  `commit` must not be
/// `state.current` itself (callers work on a copy): the changes commits are added from here.
fn main_register_commit(view: V, commit: &mut Commit, ids: &[u8], is_boundary: bool) {
    let state = view.private::<MainState>();

    string_copy_rev(&mut commit.id, ids);

    /* FIXME: lazily check index state here instead of in main_open. */
    if state.add_changes_untracked || state.add_changes_unstaged || state.add_changes_staged {
        /* When filtering by file, history simplification may prune
         * the HEAD commit from the log. Anchor the changes commits
         * to the first commit of the filtered log instead, so they
         * stay at the top of the view. The changes commits have a
         * null id and must not trigger this themselves. */
        let anchor = is_head_commit(&commit.id) || (!opt().file_args.is_null() && opt().file_filter && strcmp(&commit.id, null_id()) != 0);

        if anchor {
            main_add_changes(view, ids);
            let state = view.private::<MainState>();
            state.add_changes_untracked = false;
            state.add_changes_unstaged = false;
            state.add_changes_staged = false;
        }
    }

    let state = view.private::<MainState>();
    if state.with_graph {
        if let Some(graph) = state.graph.as_deref_mut() {
            graph.add_commit(&mut commit.graph, &commit.id, ids, is_boundary);
        }
    }
}

/// C `main_add_commit(view, type, template, title, custom)`: the line of the new commit.
fn main_add_commit(view: V, type_: LineType, template: &mut Commit, title: &[u8], custom: bool) -> Option<usize> {
    /* FIXME: More graceful handling of titles; append "..." to
     * shortened titles, etc. */
    let mut title = cstr(title);
    /* string_expand() is the identity for most titles (no tabs or control characters, short
     * enough): skip the copy then. */
    if title.len() >= SIZEOF_STR / 2 || !title.iter().all(|&c| c == b' ' || !(isspace(c) || iscntrl(c))) {
        let buf = TITLE_BUF.get();
        string_expand(buf, SIZEOF_STR / 2, title, 1);
        title = cstr(buf);
    }

    let mut commit = *template;
    let rows = view.rows::<CommitRow>();
    /* A title is shorter than SIZEOF_STR / 2. */
    commit.title = rows.add_text(&title[..title.len().min(u16::MAX as usize)]);
    let row = CommitRow::pack(&commit, rows);
    let line = add_line_alloc(view, row, type_, custom)?;

    *template = Commit::default();
    let state = view.private::<MainState>();
    state.reflogmsg.clear();

    state.adding = Some((line, commit));
    view_column_info_update(view, line);
    view.private::<MainState>().adding = None;

    let env = view.env();
    if !env.goto_id.is_empty() && strncmp(&env.goto_id, &commit.id, repo_sizeof_rev() - 1) == 0 {
        select_view_line(view, view.line[line].lineno() as usize + 1);
        view.env().goto_id.clear();
    } else if opt().start_on_head && is_head_commit(&commit.id) {
        select_view_line(view, view.line[line].lineno() as usize + 1);
        opt().start_on_head = false;
    }

    Some(line)
}

#[inline]
fn main_flush_commit(view: V, commit: &mut Commit) {
    if !commit.id.is_empty() {
        main_add_commit(view, LINE_MAIN_COMMIT, commit, b"", false);
    }
}

/// C `main_add_changes_commit(view, type, parent, title)`; `parent` `None` is C `NULL`.
fn main_add_changes_commit(view: V, type_: LineType, parent: Option<&[u8]>, title: &str) -> bool {
    /* char ids[SIZEOF_STR]; */
    let mut ids = [0u8; 2 * SIZEOF_REV];
    let sizeof_rev = repo_sizeof_rev();
    let mut ids_len = sizeof_rev;
    let mut commit = Commit::default();
    let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
    let mut tz = Timezone::default();

    let Some(parent) = parent else {
        return true;
    };
    let parent = cstr(parent);

    ids[..sizeof_rev - 1].copy_from_slice(null_id());
    if !parent.is_empty() {
        /* string_copy_rev(ids + REPO_INFO_SIZEOF_REV, parent) */
        let length = parent.iter().take(sizeof_rev - 1).position(|&c| isspace(c)).unwrap_or(parent.len().min(sizeof_rev - 1));

        ids[sizeof_rev - 1] = b' ';
        ids[sizeof_rev..sizeof_rev + length].copy_from_slice(&parent[..length]);
        ids_len += length;
    } else {
        ids_len = sizeof_rev - 1;
    }
    let ids = &ids[..ids_len];

    if time_now(&mut now, Some(&mut tz)) == 0 {
        commit.author_time.tz = tz.tz_minuteswest * 60;
        commit.commit_time.tz = commit.author_time.tz;
        commit.author_time.sec = now.tv_sec - commit.author_time.tz as libc::time_t;
        commit.commit_time.sec = commit.author_time.sec;
    }

    commit.author = Some(unknown_ident());
    commit.committer = Some(unknown_ident());
    main_register_commit(view, &mut commit, ids, false);
    let state = view.private::<MainState>();
    if state.with_graph && !parent.is_empty() {
        if let Some(graph) = state.graph.as_deref_mut() {
            graph.render_parents(&mut commit.graph);
        }
    }

    if main_add_commit(view, type_, &mut commit, title.as_bytes(), true).is_none() {
        return false;
    }

    if view.private::<MainState>().goto_line_type == type_ {
        select_view_line(view, view.lines().wrapping_sub(1));
    }

    true
}

fn main_check_index(mut view: V) -> bool {
    let mut diff = IndexDiff::default();
    let files = if opt().file_filter { opt().file_args.as_option() } else { None };

    if !index_diff(&mut diff, opt().show_untracked, false, files) {
        return false;
    }

    if diff.untracked == 0 {
        watch_apply(&mut view.watch, WATCH_INDEX_UNTRACKED_NO);
    } else {
        watch_apply(&mut view.watch, WATCH_INDEX_UNTRACKED_YES);
        view.private::<MainState>().add_changes_untracked = true;
    }

    if diff.unstaged == 0 {
        watch_apply(&mut view.watch, WATCH_INDEX_UNSTAGED_NO);
    } else {
        watch_apply(&mut view.watch, WATCH_INDEX_UNSTAGED_YES);
        view.private::<MainState>().add_changes_unstaged = true;
    }

    if diff.staged == 0 {
        watch_apply(&mut view.watch, WATCH_INDEX_STAGED_NO);
    } else {
        watch_apply(&mut view.watch, WATCH_INDEX_STAGED_YES);
        view.private::<MainState>().add_changes_staged = true;
    }

    true
}

/// C `main_add_changes(view, state, parent)`.
#[inline(always)]
fn main_add_changes(view: V, parent: &[u8]) -> bool {
    let state = view.private::<MainState>();
    let mut staged_parent = Some(parent);
    let mut unstaged_parent = Some(null_id());
    let mut untracked_parent = Some(null_id());

    if !state.add_changes_staged {
        staged_parent = None;
        unstaged_parent = Some(parent);
    }

    if !state.add_changes_unstaged {
        unstaged_parent = None;
        if !state.add_changes_staged {
            untracked_parent = Some(parent);
        }
    }

    if !state.add_changes_untracked {
        untracked_parent = None;
    }

    main_add_changes_commit(view, LINE_STAT_UNTRACKED, untracked_parent, "Untracked changes")
        && main_add_changes_commit(view, LINE_STAT_UNSTAGED, unstaged_parent, "Unstaged changes")
        && main_add_changes_commit(view, LINE_STAT_STAGED, staged_parent, "Staged changes")
}

/// C `main_check_argv(view, argv)` with `argv == opt_rev_args` (the only caller).
#[inline(never)]
fn main_check_argv(view: V) -> bool {
    let mut with_reflog = false;
    let mut i = 0;

    /* C walks the NULL terminated array while "--merge" appends to it. */
    while i < opt().rev_args.len() {
        let arg = opt().rev_args[i].clone();
        let mut arg = &arg[..];
        let mut rev_flags = RevFlags::default();
        i += 1;

        if strcmp(arg, b"--graph") == 0 {
            if let Some(column) = get_view_column(view, ViewColumnType::COMMIT_TITLE) {
                /* C: `graph = true`. */
                column.opt.commit_title.graph = GraphDisplay::V2;
                if opt().commit_order != CommitOrder::REVERSE {
                    view.private::<MainState>().with_graph = true;
                }
            }
            opt().rev_args.vec()[i - 1] = BString::new();
            continue;
        }

        if strcmp(arg, b"--merge") == 0 {
            argv_append(&mut opt().rev_args, b"--boundary");
            continue;
        }

        if strcmp(arg, b"--first-parent") == 0 {
            view.private::<MainState>().first_parent = true;
            argv_append(&mut opt().diff_options, arg);
        }

        if !argv_parse_rev_flag(arg, Some(&mut rev_flags)) {
            continue;
        }

        if rev_flags.with_reflog {
            with_reflog = true;
        }
        if !rev_flags.with_graph {
            view.private::<MainState>().with_graph = false;
        }
        arg = arg.get(rev_flags.search_offset..).unwrap_or(b"");
        /* Copy the pattern to search buffer only when starting
         * from the main view. */
        if !cstr(arg).is_empty() && view.ref_.is_empty() && view.prev.is_none() {
            string_ncopy(&mut view.env().search, SIZEOF_STR, arg);
        }
    }

    with_reflog
}

fn main_with_graph(column: Option<&ViewColumn>, flags: OpenFlags) -> GraphDisplay {
    match column {
        Some(column) if opt().commit_order != CommitOrder::REVERSE && !open_in_pager_mode(flags) && !*opt_log_follow() => {
            column.opt.commit_title.graph
        }
        _ => GraphDisplay::NO,
    }
}

/// `main_ops`
pub static MAIN_OPS: ViewOps = ViewOps {
    type_: "commit",
    id: OpsId::Head,
    flags: ViewFlag(VIEW_SEND_CHILD_ENTER.0 | VIEW_FILE_FILTER.0 | VIEW_REV_FILTER.0 | VIEW_LOG_LIKE.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<MainState>),
    open: main_open,
    read: Some(main_read),
    draw: crate::draw::view_column_draw,
    request: main_request,
    grep: crate::view::view_column_grep,
    select: main_select,
    done: Some(main_done),
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::COMMIT_TITLE) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER),
    get_column_data: Some(main_get_column_data),
};

/// `DEFINE_VIEW(main)`: `struct view main_view`.
pub static MAIN_VIEW: Global<View> = Global::new(View::new("main", &MAIN_OPS));

/// `&main_view`
#[inline]
pub fn main_view() -> V {
    V::from_global(&MAIN_VIEW)
}

/// `open_main_view(prev, flags)`
#[inline]
pub fn open_main_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, main_view(), flags);
}

/// `main_ops.open`: Open and read in all view content.
/// The command that lists the commits, unless the parents have to come from `--pretty=raw`.
fn main_log_argv(graph_display: GraphDisplay) -> [&'static [u8]; 14] {
    GIT_MAIN_LOG!(
        encoding_arg(),
        commit_order_arg_with_graph(graph_display),
        "%(mainargs)",
        "%(cmdlineargs)",
        "%(revargs)",
        "%(fileargs)",
        show_notes_arg(),
        log_custom_pretty_arg()
    )
}

/// Let the built-in history reader begin while tig starts, if the main view will need
/// it.
pub fn main_start_early() {
    let view = main_view();
    let flags = OpenFlags::default();
    let graph_display = main_with_graph(get_view_column(view, ViewColumnType::COMMIT_TITLE).as_deref(), flags);

    crate::view::start_builtin_reader_early(view, &main_log_argv(graph_display));
}

fn main_open(view: V, flags: OpenFlags) -> StatusCode {
    let mut view = view;
    let graph_display = main_with_graph(get_view_column(view, ViewColumnType::COMMIT_TITLE).as_deref(), flags);
    let pretty_custom_argv = main_log_argv(graph_display);
    let pretty_raw_argv = GIT_MAIN_LOG_RAW!(
        encoding_arg(),
        commit_order_arg_with_graph(graph_display),
        "%(mainargs)",
        "%(cmdlineargs)",
        "%(revargs)",
        "%(fileargs)",
        show_notes_arg()
    );
    let mut main_argv = &pretty_custom_argv;
    let mut changes_triggers = WATCH_NONE;

    if opt().show_changes && (repo().is_inside_work_tree || !repo().worktree.is_empty()) {
        changes_triggers = changes_triggers | WATCH_INDEX;
    }

    view.private::<MainState>().with_graph = graph_display != GraphDisplay::NO;

    /* Issue #1296: flags like --follow or --no-merges do not work with the graph when
     * they come from the main-options setting either. */
    if graph_display != GraphDisplay::NO && !opt().main_options.is_null() {
        for arg in opt().main_options.iter() {
            let mut rev_flags = RevFlags::default();

            if argv_parse_rev_flag(arg, Some(&mut rev_flags)) && !rev_flags.with_graph {
                view.private::<MainState>().with_graph = false;
                break;
            }
        }
    }

    if !opt().rev_args.is_null() && main_check_argv(view) {
        main_argv = &pretty_raw_argv;
    }

    if view.private::<MainState>().with_graph {
        let display = get_view_column(view, ViewColumnType::COMMIT_TITLE).map_or(GraphDisplay::NO, |column| column.opt.commit_title.graph);
        let graph = init_graph(display);
        if graph.is_none() {
            return ERROR_OUT_OF_MEMORY;
        }
        view.private::<MainState>().graph = graph;
    }

    if open_in_pager_mode(flags) {
        changes_triggers = WATCH_NONE;
    }

    {
        /* This calls reset_view() so must be before adding changes commits. */
        let code = begin_update(view, None, Some(&main_argv[..]), flags);

        if code != SUCCESS {
            return code;
        }
    }

    /* Register watch before changes commits are added to record the
     * start. */
    if view_can_refresh(view) {
        watch_register(&mut view.watch, WATCH_HEAD | WATCH_REFS | changes_triggers);
    }

    if !changes_triggers.is_empty() {
        main_check_index(view);
    }

    SUCCESS
}

/// `main_ops.done`: Release resources when reloading the view.
pub fn main_done(view: V) {
    let state = view.private::<MainState>();

    /* The canvases of the commits live in the graph's arena. */
    if let Some(graph) = state.graph.take() {
        graph.done();
    }

    state.reflog = Vec::new();
}

#[inline]
fn main_get_commit_refs(mut view: V, line: usize, id: &[u8]) -> Option<&'static Ref> {
    let mut refs = None;

    if !view.line[line].no_commit_refs() {
        refs = get_ref_list(id);
        if refs.is_none() {
            view.line[line].set_no_commit_refs(true);
        }
    }

    refs
}

/// `main_ops.get_column_data`: Extract the column data of a line.
pub fn main_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    let state = view.private::<MainState>();
    /* The id of a row has no storage a slice could point to: it is unpacked into one of
     * a few slots used in turn, so that the column data of two lines (sorting) can be
     * alive at the same time. */
    static ID_SLOTS: Global<([Rev; 4], usize)> = Global::new(([Rev::EMPTY; 4], 0));
    let commit = match state.adding {
        Some((adding, commit)) if adding == line => commit,
        _ => main_commit(view, line),
    };
    let slots = ID_SLOTS.get();
    slots.1 = (slots.1 + 1) % slots.0.len();
    slots.0[slots.1] = commit.id;
    let id: &'static Rev = detach(&slots.0[slots.1]);
    let use_author_date = get_view_column(view, ViewColumnType::DATE).is_some_and(|column| column.opt.date.use_author);

    column_data.author = commit.author;
    column_data.committer = commit.committer;
    column_data.date = Some(if use_author_date { commit.author_time } else { commit.commit_time });
    column_data.id = Some(id.as_bytes());

    column_data.commit_title = Some(detach(view.rows::<CommitRow>().text(commit.title)));
    if state.with_graph {
        column_data.graph = state.graph.as_deref().map(|graph| detach(graph));
        column_data.graph_canvas = Some(commit.graph);
    }

    column_data.refs = main_get_commit_refs(view, line, &commit.id);

    true
}

/// C `main_add_reflog(view, state, reflog)`.
fn main_add_reflog(mut view: V, reflog: &[u8]) -> bool {
    let state = view.private::<MainState>();
    let reflog = cstr(reflog);

    let Some(end) = memchr(reflog, b'}') else {
        return false;
    };
    let reflog = &reflog[..end + 1];

    state.reflog.push(reflog.to_vec());
    let id_width = reflog.len() as i32;
    if state.reflog_width < id_width {
        state.reflog_width = id_width;
        if get_view_column(view, ViewColumnType::ID).is_some_and(|column| column.opt.id.display) {
            view.force_redraw = true;
        }
    }

    true
}

/// `main_ops.read`: Reads git log --pretty=raw output and parses it into the commit struct
/// (`None`: end of data).
pub fn main_read(mut view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    let state = view.private::<MainState>();

    let Some(buf) = buf else {
        let mut commit = state.current;
        main_flush_commit(view, &mut commit);
        view.private::<MainState>().current = commit;

        /* The filtered log may be empty, e.g. when the paths have no
         * commit history; add the changes commits on their own. */
        let state = view.private::<MainState>();
        if !opt().file_args.is_null() && opt().file_filter && (state.add_changes_untracked || state.add_changes_unstaged || state.add_changes_staged) {
            let head_id = repo().head_id;
            main_add_changes(view, &head_id);
            let state = view.private::<MainState>();
            state.add_changes_untracked = false;
            state.add_changes_unstaged = false;
            state.add_changes_staged = false;
        }

        if !force_stop && failed_to_load_initial_view(view) {
            /* Issue #445: a repository without commits is not an error; start with an
             * empty view like the one reached from the status view there. */
            if !crate::refdb::is_initial_commit() {
                die!("No revisions match the given arguments.");
            }
            report!("No commits yet");
        }
        if view.lines() > 0 {
            let last = view.lines() - 1;

            view.line[last].set_dirty(true);
            if main_commit(view, last).author.is_none() {
                view.line.pop();
            }
        }

        if let Some(graph) = view.private::<MainState>().graph.as_deref_mut() {
            graph.done_rendering();
        }
        if !force_stop {
            update_commit_graph_cache(view.lines());
        }
        return true;
    };
    let buf: &[u8] = buf;

    /* Skip remaining lines of notes until <ETX>. */
    if state.has_notes {
        if cstr(buf) == b"\x03" {
            state.has_notes = false;
        }
        return true;
    }

    let type_ = get_line_type(buf);
    if type_ == LINE_COMMIT {
        state.in_header = true;
        let mut pos = "commit ".len().min(buf.len());
        let is_boundary = buf.get(pos) == Some(&b'-');
        while pos < buf.len() && buf[pos] != 0 && !isalnum(buf[pos]) {
            pos += 1;
        }

        let mut commit = state.current;
        main_flush_commit(view, &mut commit);

        let author = io_memchr(buf, Some(pos), 0);

        let mut ids = cstr(&buf[pos..]);
        if view.private::<MainState>().first_parent {
            let parent = memchr(ids, b' ');
            let parent_end = parent.and_then(|parent| memchr(&ids[parent + 1..], b' ').map(|end| parent + 1 + end));

            if let Some(parent_end) = parent_end {
                ids = &ids[..parent_end];
            }
        }

        main_register_commit(view, &mut commit, ids, is_boundary);

        if let Some(author) = author {
            let committer = io_memchr(buf, Some(author), 0);
            let title = io_memchr(buf, committer, 0);
            let state = view.private::<MainState>();

            parse_author_line(&buf[author..], Some(&mut commit.author), Some(&mut commit.author_time));
            if let Some(committer) = committer {
                parse_author_line(&buf[committer..], Some(&mut commit.committer), Some(&mut commit.commit_time));
            }
            if state.with_graph {
                if let Some(graph) = state.graph.as_deref_mut() {
                    graph.render_parents(&mut commit.graph);
                }
            }
            if let Some(title) = title {
                let notes = io_memchr(buf, Some(title), 0);

                state.has_notes = notes.is_some_and(|notes| buf.get(notes) != Some(&b'\x03'));
                let type_ = if state.has_notes { LINE_MAIN_ANNOTATED } else { LINE_MAIN_COMMIT };
                main_add_commit(view, type_, &mut commit, &buf[title..], false);
            }
        }

        view.private::<MainState>().current = commit;
        return true;
    }

    let commit = &mut state.current;
    if commit.id.is_empty() {
        return true;
    }

    /* Empty line separates the commit header from the log itself. */
    if buf.first().map_or(true, |&c| c == 0) {
        state.in_header = false;
    }

    match type_ {
        LINE_PP_REFLOG => {
            if !main_add_reflog(view, buf.get("Reflog: ".len()..).unwrap_or(b"")) {
                return false;
            }
        }

        LINE_PP_REFLOGMSG => {
            let line = cstr(buf.get("Reflog message: ".len()..).unwrap_or(b""));
            string_ncopy(&mut state.reflogmsg, SIZEOF_STR / 2, line);
        }

        LINE_PARENT => {
            if state.with_graph {
                if let Some(graph) = state.graph.as_deref_mut() {
                    graph.add_parent(Some(buf.get("parent ".len()..).unwrap_or(b"")));
                }
            }
        }

        LINE_AUTHOR => {
            parse_author_line(buf.get("author ".len()..).unwrap_or(b""), Some(&mut commit.author), Some(&mut commit.author_time));
            if state.with_graph {
                if let Some(graph) = state.graph.as_deref_mut() {
                    graph.render_parents(&mut commit.graph);
                }
            }
        }

        LINE_COMMITTER => {
            parse_author_line(buf.get("committer ".len()..).unwrap_or(b""), Some(&mut commit.committer), Some(&mut commit.commit_time));
        }

        _ => {
            /* Fill in the commit title if it has not already been set. */
            /* (C: `*commit->title`, which is never set for `state->current`.) */

            /* Skip lines in the commit header. */
            if state.in_header {
                return true;
            }

            /* Require titles to start with a non-space character at the
             * offset used by git log. */
            if strncmp(buf, b"    ", 4) != 0 {
                return true;
            }
            let mut line = &buf[4..];
            /* Well, if the title starts with a whitespace character,
             * try to be forgiving.  Otherwise we end up with no title. */
            while let [c, rest @ ..] = line {
                if !isspace(*c) {
                    break;
                }
                line = rest;
            }
            if line.first().map_or(true, |&c| c == 0) {
                return true;
            }
            let mut commit = state.current;
            if !cstr(&state.reflogmsg).is_empty() {
                /* main_add_commit() clears the reflog message. */
                let reflogmsg = std::mem::take(&mut state.reflogmsg);
                main_add_commit(view, LINE_MAIN_COMMIT, &mut commit, &reflogmsg, false);
            } else {
                main_add_commit(view, LINE_MAIN_COMMIT, &mut commit, line, false);
            }
            view.private::<MainState>().current = commit;
        }
    }

    true
}

/// `main_ops.request`: Handle a request for the selected line.
pub fn main_request(mut view: V, request: Request, line: usize) -> Request {
    let line_type = view.line[line].type_;
    let flags = if request != REQ_VIEW_DIFF
        && (view_is_displayed(view)
            || ((line_type == LINE_MAIN_COMMIT || line_type == LINE_MAIN_ANNOTATED) && !view_is_displayed(diff_view()))
            || line_type == LINE_STAT_UNSTAGED
            || line_type == LINE_STAT_STAGED
            || line_type == LINE_STAT_UNTRACKED)
    {
        OPEN_SPLIT
    } else {
        OPEN_DEFAULT
    };

    match request {
        REQ_VIEW_DIFF | REQ_ENTER => {
            if (view_is_displayed(view) && display()[0] != Some(view)) || (!view_is_displayed(view) && flags == OPEN_SPLIT) {
                maximize_view(view, true);
                if view.parent.is_some() {
                    view.parent = None;
                }
            }

            if line_type == LINE_STAT_UNSTAGED || line_type == LINE_STAT_STAGED {
                open_stage_view(Some(view), None, line_type, flags);
            } else if line_type == LINE_STAT_UNTRACKED {
                open_status_view(Some(view), true, flags);
            } else {
                open_diff_view(Some(view), flags);
            }
        }

        REQ_VIEW_STAGE => {
            if line_type == LINE_STAT_UNSTAGED || line_type == LINE_STAT_STAGED {
                open_stage_view(Some(view), None, line_type, OPEN_DEFAULT);
            } else {
                return request;
            }
        }

        REQ_VIEW_BLAME => {
            let id = main_commit(view, line).id;

            if string_rev_is_null(&id) {
                view.env().ref_.clear();
            } else {
                string_copy_rev(&mut view.env().ref_, &id);
            }
            return request;
        }

        REQ_REFRESH => {
            load_refs(true);
            refresh_view(view);
        }

        REQ_PARENT => {
            let pos = view.pos;

            if push_view_history_state(MAIN_VIEW_HISTORY.get(), &pos, Some(&pos.lineno)).is_some() {
                goto_id(view, b"%(commit)^", true, false);
            } else {
                report!("Failed to save current view state");
            }
        }

        REQ_BACK => {
            let mut pos = view.pos;

            if pop_view_history_state(MAIN_VIEW_HISTORY.get(), Some(&mut pos), None) {
                view.pos = pos;
                redraw_view(view);
            } else {
                report!("Already at start of history");
            }
        }

        REQ_MOVE_NEXT_MERGE | REQ_MOVE_PREV_MERGE => {
            find_merge(view, request);
        }

        _ => return request,
    }

    REQ_NONE
}

/// `main_ops.select`: Select a line.
pub fn main_select(mut view: V, line: usize) {
    let commit = main_commit(view, line);
    let line_type = view.line[line].type_;

    if line_type == LINE_STAT_STAGED || line_type == LINE_STAT_UNSTAGED || line_type == LINE_STAT_UNTRACKED {
        let title = detach(view.rows::<CommitRow>().text(commit.title));

        string_ncopy(&mut view.ref_, SIZEOF_REF, title);
        status_stage_info(&mut view.env().status, SIZEOF_STR, line_type, None);
    } else {
        let state = view.private::<MainState>();
        let ref_ = main_get_commit_refs(view, line, &commit.id);

        if !state.reflog.is_empty() {
            /* C: `assert(state->reflogs >= line->lineno)`, compiled out by NDEBUG. */
            let lineno = view.line[line].lineno() as usize;
            let reflog: &[u8] = state.reflog.get(lineno.wrapping_sub(1)).map_or(b"", |reflog| &reflog[..]);

            string_ncopy(&mut view.ref_, SIZEOF_REF, reflog);
        } else {
            string_copy_rev(&mut view.ref_, &commit.id);
        }
        let env = view.env();
        if let Some(ref_) = ref_ {
            ref_update_env(env, ref_, true);
        } else {
            env.tag.clear();
            env.remote.clear();
            env.branch.clear();
            env.refname.clear();
        }
        env.status.clear();
    }
    string_copy_rev(&mut view.env().commit, &commit.id);
    view.env().blob.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_rev_round_trip() {
        let mut store = RowStore::<CommitRow>::new();
        let ids: [&[u8]; 11] = [
            b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            b"0123456789abcdef0123456789abcdef0123456789abcdef0",
            b"",
            b"a",
            b"0123456789abcdef0123456789abcdef01234567",
            b"0123456789ABCDEF0123456789abcdef01234567",
            b"0123456789abcdef0123456789abcdef0123456g",
            b"0123456789abcdef0123",
            b"0123456789abcdef01234",
            b"0123456789abcdef0123456789abcdef0123456",
            b"\xff\x00zz--------------------------------xx",
        ];

        for id in ids {
            let packed = PackedRev::pack(&Rev::from_bytes(id), &mut store);

            assert_eq!(packed.unpack(&store).as_bytes(), id);
        }
    }
}
