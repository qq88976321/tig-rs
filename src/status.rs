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

//! status.c / status.h — the status view.

use crate::argv::{argv_flag_file_filter, argv_format, Argv};
use crate::curses::doupdate;
use crate::display::{displayed_views, get_cursor_pos, open_editor, open_external_viewer, set_cursor_pos, view_is_displayed};
use crate::io::{io_done, io_error, io_get, io_open, io_read_buf, io_run, io_run_bg, io_run_fg, io_write, Io, IO_RD, IO_WR};
use crate::keys::get_view_key;
use crate::line::*;
use crate::main_view::{main_status_exists, main_view};
use crate::options::{opt, ViewColumnOptions};
use crate::prompt::prompt_yesno;
use crate::refdb::{get_canonical_ref, is_initial_commit};
use crate::repo::{load_repo_head, null_id, repo, repo_sizeof_rev, update_index};
use crate::request::*;
use crate::stage::open_stage_view;
use crate::string::{cstr, isspace, strcmp, string_copy_rev, string_ncopy, suffixcmp, to_cstring, BString, Rev};
use crate::tig::{SIZEOF_REF, SIZEOF_STR};
use crate::types::{ViewColumnType, VIEW_COLUMN_SECTION};
use crate::util::{detach, Global, StatusCode, SUCCESS};
use crate::view::*;
use crate::watch::*;

/// `status.old` / `status.new`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusFile {
    pub mode: libc::mode_t,
    pub rev: Rev,
    /// `char name[SIZEOF_STR]`
    pub name: BString,
}

impl StatusFile {
    pub const fn new() -> StatusFile {
        StatusFile { mode: 0, rev: Rev::new(), name: Vec::new() }
    }
}

/// `struct status`: one changed file, as passed between the status, stage and main views.
///
/// This is the interchange type (C: a 2148 byte struct).  The status view's *rows* should
/// be a compact `Copy` struct with [`TextRef`] names in `view.rows::<..>()` (no `Vec` per
/// line) from which a `Status` is built on demand; that row type is private to this module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub status: u8,
    pub old: StatusFile,
    pub new: StatusFile,
}

impl Status {
    /// `memset(&status, 0, sizeof(status))`
    pub const fn new() -> Status {
        Status { status: 0, old: StatusFile::new(), new: StatusFile::new() }
    }
}

/// The status view's row type (C: a whole `struct status` per line).  The names live in the
/// row store's text arena.
#[derive(Clone, Copy, Debug, Default)]
struct StatusRow {
    status: u8,
    old_mode: libc::mode_t,
    new_mode: libc::mode_t,
    old_rev: Rev,
    new_rev: Rev,
    old_name: TextRef,
    new_name: TextRef,
}

/// A borrowed `struct status *`: either a [`Status`] or a row of the status view.
#[derive(Clone, Copy)]
struct StatusRef<'a> {
    status: u8,
    old_mode: libc::mode_t,
    new_mode: libc::mode_t,
    old_rev: &'a [u8],
    old_name: &'a [u8],
    new_name: &'a [u8],
}

impl<'a> StatusRef<'a> {
    fn new(status: &'a Status) -> StatusRef<'a> {
        StatusRef {
            status: status.status,
            old_mode: status.old.mode,
            new_mode: status.new.mode,
            old_rev: cstr(&status.old.rev),
            old_name: cstr(&status.old.name),
            new_name: cstr(&status.new.name),
        }
    }

    /// `line->data` of a status view line that has data.
    fn from_line(view: V, line: usize) -> StatusRef<'static> {
        let rows: &'static RowStore<StatusRow> = view.rows::<StatusRow>();
        let row = &rows.rows[view.line[line].data as usize];

        StatusRef {
            status: row.status,
            old_mode: row.old_mode,
            new_mode: row.new_mode,
            old_rev: row.old_rev.as_bytes(),
            old_name: rows.text(row.old_name),
            new_name: rows.text(row.new_name),
        }
    }
}

/// `*(struct status *) line->data` of a status view line that has data, as the interchange
/// type.
fn status_from_line(view: V, line: usize) -> Status {
    let rows: &'static RowStore<StatusRow> = view.rows::<StatusRow>();
    let row = rows.rows[view.line[line].data as usize];

    Status {
        status: row.status,
        old: StatusFile { mode: row.old_mode, rev: row.old_rev, name: rows.text(row.old_name).to_vec() },
        new: StatusFile { mode: row.new_mode, rev: row.new_rev, name: rows.text(row.new_name).to_vec() },
    }
}

/// `line->data != NULL` for any line index.  C reads one line past the end in a few places
/// (`line[1].data`); the line array is zero filled there, so that is "no data".
#[inline]
fn line_has_data(view: V, line: usize) -> bool {
    view.line.get(line).is_some_and(|line| line.has_data())
}

/// `line->type` for any line index (zero, i.e. not a status line type, past the end).
#[inline]
fn line_type(view: V, line: usize) -> LineType {
    view.line.get(line).map_or(LineType(0), |line| line.type_)
}

/*
 * Status backend
 */

/// `static char status_onbranch[SIZEOF_STR]`
static STATUS_ONBRANCH: Global<BString> = Global::new(Vec::new());
static SHOW_UNTRACKED_ONLY: Global<bool> = Global::new(false);
static NO_FILES_STAGED: Global<bool> = Global::new(false);

/// C `open_status_view(prev, untracked_only, flags)`.
pub fn open_status_view(prev: Option<V>, untracked_only: bool, flags: OpenFlags) {
    let mut flags = flags;

    if *SHOW_UNTRACKED_ONLY.get() != untracked_only {
        *SHOW_UNTRACKED_ONLY.get() = untracked_only;
        flags |= OPEN_RELOAD;
    }
    open_view(prev, status_view(), flags);
}

/* This should work even for the "On branch" line. */
#[inline]
fn status_has_none(view: V, line: usize) -> bool {
    view_has_line(view, line) && !line_has_data(view, line + 1)
}

/// C `strtoul(str, NULL, 8)`.
fn strtoul_octal(str: &[u8]) -> u64 {
    let mut pos = 0;
    let mut negative = false;
    let mut value: u64 = 0;

    while pos < str.len() && isspace(str[pos]) {
        pos += 1;
    }
    if pos < str.len() && (str[pos] == b'-' || str[pos] == b'+') {
        negative = str[pos] == b'-';
        pos += 1;
    }
    while pos < str.len() && (b'0'..=b'7').contains(&str[pos]) {
        value = value.wrapping_mul(8).wrapping_add((str[pos] - b'0') as u64);
        pos += 1;
    }
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}

/// The parsing part of [`status_get_diff`], for a status view row.
#[inline]
fn status_get_diff_row(file: &mut StatusRow, buf: &[u8]) -> bool {
    const OLD_MODE: usize = 1;
    const NEW_MODE: usize = 8;
    const OLD_REV: usize = 15;
    let new_rev: usize = 15 + repo_sizeof_rev();
    let status: usize = 15 + 2 * repo_sizeof_rev();

    if buf.len() < status + 1
        || buf[OLD_MODE - 1] != b':'
        || buf[NEW_MODE - 1] != b' '
        || buf[OLD_REV - 1] != b' '
        || buf[new_rev - 1] != b' '
        || buf[status - 1] != b' '
    {
        return false;
    }

    file.status = buf[status];

    string_copy_rev(&mut file.old_rev, &buf[OLD_REV..]);
    string_copy_rev(&mut file.new_rev, &buf[new_rev..]);

    file.old_mode = strtoul_octal(&buf[OLD_MODE..]) as libc::mode_t;
    file.new_mode = strtoul_octal(&buf[NEW_MODE..]) as libc::mode_t;

    true
}

/* Get fields from the diff line:
 * :100644 100644 06a5d6ae9eca55be2e0e585a152e6b1336f2b20e 0000000000000000000000000000000000000000 M
 */
/// C `status_get_diff(file, buf, bufsize)`: parse one raw diff line (`buf[..bufsize]` is
/// `buf` here).
pub fn status_get_diff(file: &mut Status, buf: &[u8]) -> bool {
    let mut row = StatusRow { old_rev: file.old.rev, new_rev: file.new.rev, ..StatusRow::default() };

    if !status_get_diff_row(&mut row, buf) {
        return false;
    }

    file.status = row.status;
    file.old.rev = row.old_rev;
    file.new.rev = row.new_rev;
    file.old.mode = row.old_mode;
    file.new.mode = row.new_mode;
    file.old.name.clear();
    file.new.name.clear();

    true
}

/// `string_ncopy(file->name, buf.data, buf.size)` for a `char name[SIZEOF_STR]`: what ends
/// up in the name.
#[inline]
fn status_name(buf: &[u8]) -> &[u8] {
    let name = cstr(buf);

    &name[..name.len().min(SIZEOF_STR - 1)]
}

fn status_run(mut view: V, argv: &[&[u8]], status: u8, type_: LineType) -> bool {
    let mut unmerged: Option<usize> = None;
    let mut io = Io::new();
    let mut status_argv = Argv::new();
    let format_flags = if opt().file_filter { argv_flag_file_filter } else { 0 };
    let ok = argv_format(view.env(), &mut status_argv, argv, format_flags) && io_run(&mut io, IO_RD, Some(&repo().exec_dir[..]), &[], &status_argv);

    drop(status_argv);
    if !ok {
        return false;
    }

    add_line_nodata(view, type_);

    loop {
        let Some(buf) = io_get(&mut io, 0, true) else {
            break;
        };
        let mut file = StatusRow::default();
        let mut has_old_name = false;

        /* Parse diff info part. */
        let buf = if status != 0 {
            file.status = status;
            if status == b'A' {
                file.old_rev = Rev::from_bytes(null_id());
            }
            buf
        } else {
            if !status_get_diff_row(&mut file, buf) {
                io_done(&mut io);
                return false;
            }

            match io_get(&mut io, 0, true) {
                Some(buf) => buf,
                None => break,
            }
        };

        /* Grab the old name for rename/copy. */
        let buf = if file.status == b'R' || file.status == b'C' {
            let name = status_name(buf);

            has_old_name = !name.is_empty();
            file.old_name = view.rows::<StatusRow>().add_text(name);

            match io_get(&mut io, 0, true) {
                Some(buf) => buf,
                None => break,
            }
        } else {
            buf
        };

        /* git-ls-files just delivers a NUL separated list of
         * file names similar to the second half of the
         * git-diff-* output. */
        let name = status_name(buf);

        /* Collapse all modified entries that follow an associated
         * unmerged entry. */
        if let Some(unmerged_line) = unmerged {
            let unmerged_name = view.row::<StatusRow>(unmerged_line).new_name;

            if view.rows::<StatusRow>().text(unmerged_name) == name {
                view.row::<StatusRow>(unmerged_line).status = b'U';
                unmerged = None;
                continue;
            }
        }

        file.new_name = view.rows::<StatusRow>().add_text(name);
        if !has_old_name {
            file.old_name = file.new_name;
        }

        let Some(line) = add_line_alloc(view, file, type_, false) else {
            io_done(&mut io);
            return false;
        };
        view_column_info_update(view, line);
        if file.status == b'U' {
            unmerged = Some(line);
        }
    }

    if io_error(&io) != 0 {
        io_done(&mut io);
        return false;
    }

    if !line_has_data(view, view.lines().wrapping_sub(1)) {
        add_line_nodata(view, LINE_STAT_NONE);
        if type_ == LINE_STAT_STAGED {
            watch_apply(&mut view.watch, WATCH_INDEX_STAGED_NO);
            *NO_FILES_STAGED.get() = true;
        } else if type_ == LINE_STAT_UNSTAGED {
            watch_apply(&mut view.watch, WATCH_INDEX_UNSTAGED_NO);
        } else if type_ == LINE_STAT_UNTRACKED {
            watch_apply(&mut view.watch, WATCH_INDEX_UNTRACKED_NO);
        }
    } else {
        if type_ == LINE_STAT_STAGED {
            watch_apply(&mut view.watch, WATCH_INDEX_STAGED_YES);
            *NO_FILES_STAGED.get() = false;
        } else if type_ == LINE_STAT_UNSTAGED {
            watch_apply(&mut view.watch, WATCH_INDEX_UNSTAGED_YES);
        } else if type_ == LINE_STAT_UNTRACKED {
            watch_apply(&mut view.watch, WATCH_INDEX_UNTRACKED_YES);
        }
    }

    io_done(&mut io);
    true
}

/* Restore the previous line number to stay in the context or select a
 * line with something that can be updated. */
fn status_restore(mut view: V) {
    if !check_position(&view.prev_pos) {
        return;
    }

    let lines = view.lines();

    if view.prev_pos.lineno >= lines {
        view.prev_pos.lineno = lines.wrapping_sub(1);
    }
    while view.prev_pos.lineno < lines && !line_has_data(view, view.prev_pos.lineno) {
        view.prev_pos.lineno += 1;
    }
    while view.prev_pos.lineno > 0 && !line_has_data(view, view.prev_pos.lineno) {
        view.prev_pos.lineno -= 1;
    }

    /* If the above fails, always skip the "On branch" line. */
    if view.prev_pos.lineno < lines {
        view.pos.lineno = view.prev_pos.lineno;
    } else {
        view.pos.lineno = 1;
    }

    if view.prev_pos.offset > view.pos.lineno {
        view.pos.offset = view.pos.lineno;
    } else if view.prev_pos.offset < lines {
        view.pos.offset = view.prev_pos.offset;
    }

    clear_position(&mut view.prev_pos);
}

fn status_branch_tracking_info(buf: &mut BString, buf_len: usize, head: &[u8], remote: &[u8]) -> bool {
    if !string_format!(*buf, buf_len, "%s...%s", head, remote) {
        return false;
    }

    let mut io = Io::new();
    {
        let tracking_info_argv = argv!["git", "rev-list", "--left-right", &*buf];

        if !io_run(&mut io, IO_RD, Some(&repo().exec_dir[..]), &[], &tracking_info_argv) {
            return false;
        }
    }

    let mut ahead: i32 = 0;
    let mut behind: i32 = 0;

    while let Some(result) = io_get(&mut io, b'\n', true) {
        if !result.is_empty() {
            if result[0] == b'<' {
                ahead += 1;
            } else if result[0] == b'>' {
                behind += 1;
            }
        }
    }

    let io_failed = io_error(&io) != 0;
    io_done(&mut io);

    if io_failed {
        return false;
    }

    if ahead == 0 && behind == 0 {
        return string_format!(*buf, buf_len, "Your branch is up-to-date with '%s'.", remote);
    } else if ahead > 0 && behind > 0 {
        return string_format!(
            *buf,
            buf_len,
            "Your branch and '%s' have diverged, and have %d and %d different commits each, respectively",
            remote,
            ahead,
            behind
        );
    } else if ahead > 0 {
        return string_format!(*buf, buf_len, "Your branch is ahead of '%s' by %d commit%s.", remote, ahead, if ahead > 1 { "s" } else { "" });
    } else if behind > 0 {
        return string_format!(*buf, buf_len, "Your branch is behind '%s' by %d commit%s.", remote, behind, if behind > 1 { "s" } else { "" });
    }

    false
}

fn status_update_onbranch() {
    static PATHS: [(&str, Option<&str>, &str); 8] = [
        ("rebase-apply/rebasing", Some("rebase-apply/head-name"), "Rebasing"),
        ("rebase-apply/applying", Some("rebase-apply/head-name"), "Applying mailbox to"),
        ("rebase-apply/", Some("rebase-apply/head-name"), "Rebasing mailbox onto"),
        ("rebase-merge/interactive", Some("rebase-merge/head-name"), "Interactive rebase"),
        ("rebase-merge/", Some("rebase-merge/head-name"), "Rebase merge"),
        ("MERGE_HEAD", None, "Merging"),
        ("BISECT_LOG", None, "Bisecting"),
        ("HEAD", None, "On branch"),
    ];
    let status_onbranch = STATUS_ONBRANCH.get();
    let mut buf = BString::new();

    if is_initial_commit() {
        string_ncopy(status_onbranch, SIZEOF_STR, b"Initial commit");
        return;
    }

    for (path, head_path, prefix) in PATHS {
        let mut prefix = prefix;
        let mut head: BString = cstr(&repo().head).to_vec();
        let mut tracking_info: &[u8] = b"";
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };

        if !string_format!(buf, SIZEOF_STR, "%s/%s", repo().git_dir, path) || unsafe { libc::lstat(to_cstring(&buf).as_ptr(), &mut stat) } < 0 {
            continue;
        }

        if let Some(head_path) = head_path {
            let mut io = Io::new();

            if io_open!(&mut io, "%s/%s", repo().git_dir, head_path) && io_read_buf(&mut io, &mut buf, SIZEOF_STR, false) {
                let name = cstr(&buf);

                head = name.strip_prefix(b"refs/heads/").unwrap_or(name).to_vec();
            }
        }

        if head.is_empty() && path == "HEAD" && !repo().head_id.is_empty() {
            let ref_ = get_canonical_ref(&repo().head_id);

            prefix = "HEAD detached at";
            head = repo().head_id.to_vec();

            if let Some(ref_) = ref_ {
                if strcmp(ref_.name(), b"HEAD") != 0 {
                    head = cstr(ref_.name()).to_vec();
                }
            }
        } else if head_path.is_none() && !cstr(&repo().upstream).is_empty() {
            let upstream = repo().upstream.clone();

            if status_branch_tracking_info(&mut buf, SIZEOF_STR, &head, &upstream) {
                tracking_info = &buf;
            }
        }

        let formatted = if tracking_info.is_empty() {
            string_format!(*status_onbranch, SIZEOF_STR, "%s %s", prefix, head)
        } else {
            string_format!(*status_onbranch, SIZEOF_STR, "%s %s. %s", prefix, head, tracking_info)
        };

        if !formatted {
            string_ncopy(status_onbranch, SIZEOF_STR, &repo().head);
        }
        return;
    }

    string_ncopy(status_onbranch, SIZEOF_STR, b"Not currently on any branch");
}

fn status_read_untracked(view: V) -> bool {
    if !opt().status_show_untracked_files {
        return add_line_nodata(view, LINE_STAT_UNTRACKED).is_some() && add_line_nodata(view, LINE_STAT_NONE).is_some();
    }

    let show_untracked_dirs = opt().status_show_untracked_dirs;
    let status_list_other_argv = argv![
        "git", "ls-files", "-z", "--others", "--exclude-standard",
        if show_untracked_dirs { "" } else { "--directory" },
        if show_untracked_dirs { "" } else { "--no-empty-directory" },
        "--", "%(fileargs)"
    ];

    status_run(view, &status_list_other_argv, b'?', LINE_STAT_UNTRACKED)
}

/// `status_ops.open`: Open and read in all view content.
///
/// First parse staged info using git-diff-index(1), then parse unstaged
/// info using git-diff-files(1), and finally untracked files using
/// git-ls-files(1).
fn status_open(mut view: V, flags: OpenFlags) -> StatusCode {
    let status_diff_index_argv = GIT_DIFF_STAGED_FILES!("-z");
    let status_diff_files_argv = GIT_DIFF_UNSTAGED_FILES!("-z");
    let status_list_no_head_argv = argv!["git", "ls-files", "-z", "--cached", "--exclude-standard", "--", "%(fileargs)"];
    let initial_commit = is_initial_commit();
    let staged_argv: &[&[u8]] = if initial_commit { &status_list_no_head_argv } else { &status_diff_index_argv };
    let staged_status = if initial_commit { b'A' } else { 0 };

    if !(repo().is_inside_work_tree || !cstr(&repo().worktree).is_empty()) {
        return error!("The status view requires a working tree");
    }

    reset_view(view);

    /* FIXME: Watch untracked files and on-branch info. */
    watch_register(&mut view.watch, WATCH_INDEX);

    add_line_nodata(view, LINE_HEADER);
    status_update_onbranch();

    if opt().file_args.is_null() || !opt().file_filter {
        update_index();
    }

    let show_untracked_only = *SHOW_UNTRACKED_ONLY.get();

    if (!show_untracked_only && !status_run(view, staged_argv, staged_status, LINE_STAT_STAGED))
        || (!show_untracked_only && !status_run(view, &status_diff_files_argv, 0, LINE_STAT_UNSTAGED))
        || !status_read_untracked(view)
    {
        return error!("Failed to load status data");
    }

    /* Restore the exact position or use the specialized restore
     * mode? */
    status_restore(view);
    SUCCESS
}

/// C `static struct view_column group_column` of `status_get_column_data()`.
static GROUP_COLUMN: Global<Option<ViewColumn>> = Global::new(None);

/// `status_ops.get_column_data`: Extract the column data of a line.
fn status_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    let line_type = view.line[line].type_;

    if !view.line[line].has_data() {
        let group_column = GROUP_COLUMN.get().get_or_insert_with(|| ViewColumn {
            next: std::ptr::null_mut(),
            type_: VIEW_COLUMN_SECTION,
            width: 0,
            prev_opt: ViewColumnOptions::default(),
            opt: ViewColumnOptions::default(),
            hidden: false,
        });
        let text: &'static [u8];
        let type_;

        column_data.section = &mut *group_column;
        group_column.type_ = VIEW_COLUMN_SECTION;

        match line_type {
            LINE_STAT_STAGED => {
                type_ = LINE_SECTION;
                text = b"Changes to be committed:";
            }

            LINE_STAT_UNSTAGED => {
                type_ = LINE_SECTION;
                text = b"Changes not staged for commit:";
            }

            LINE_STAT_UNTRACKED => {
                type_ = LINE_SECTION;
                text = b"Untracked files:";
            }

            LINE_STAT_NONE => {
                type_ = LINE_DEFAULT;
                if !opt().status_show_untracked_files && 0 < line && view.line[line - 1].type_ == LINE_STAT_UNTRACKED {
                    text = b"  (not shown)";
                } else {
                    text = b"  (no files)";
                }
            }

            LINE_HEADER => {
                type_ = LINE_HEADER;
                text = detach(&STATUS_ONBRANCH.get()[..]);
            }

            _ => return false,
        }

        group_column.opt.section.text = Some(text);
        group_column.opt.section.type_ = type_;
    } else {
        let status = StatusRef::from_line(view, line);

        column_data.status = Some(status.status);
        column_data.file_name = Some(status.new_name);
    }
    true
}

fn status_enter(view: V, line: usize, flags: OpenFlags) -> Request {
    let has_status = view.line[line].has_data();
    let type_ = view.line[line].type_;

    if type_ == LINE_STAT_NONE || (!has_status && line_type(view, line + 1) == LINE_STAT_NONE) {
        if displayed_views() == 2 {
            maximize_view(view, true);
        }
        report!("No file to diff");
        return REQ_NONE;
    }

    match type_ {
        LINE_STAT_STAGED | LINE_STAT_UNSTAGED => {}

        LINE_STAT_UNTRACKED => {
            if !has_status {
                report!("No file to show");
                return REQ_NONE;
            }

            if suffixcmp(StatusRef::from_line(view, line).new_name, -1, b"/") == 0 {
                report!("Cannot display a directory");
                return REQ_NONE;
            }
        }

        _ => {
            if displayed_views() == 2 {
                maximize_view(view, true);
            }
            report!("Nothing to enter");
            return REQ_NONE;
        }
    }

    let status = if has_status { Some(status_from_line(view, line)) } else { None };

    open_stage_view(Some(view), status.as_ref(), type_, flags);
    REQ_NONE
}

pub fn status_exists(view: V, status: Option<&Status>, type_: LineType) -> bool {
    refresh_view(view);

    let mut lineno = 0;
    while lineno < view.lines() {
        let line = view.line[lineno];

        if line.type_ == type_ {
            let found = if !line.has_data() {
                !status.is_some_and(|status| status.status != 0) && line_has_data(view, lineno + 1)
            } else {
                status.is_some_and(|status| strcmp(&status.new.name, StatusRef::from_line(view, lineno).new_name) == 0)
            };

            if found {
                select_view_line(view, lineno);
                status_restore(view);
                return true;
            }
        }
        lineno += 1;
    }

    false
}

fn status_update_prepare(io: &mut Io, type_: LineType) -> bool {
    let staged_argv = argv!["git", "update-index", "-z", "--index-info"];
    let others_argv = argv!["git", "update-index", "-z", "--add", "--remove", "--stdin"];

    match type_ {
        LINE_STAT_STAGED => io_run(io, IO_WR, Some(&repo().exec_dir[..]), &[], &staged_argv),

        LINE_STAT_UNSTAGED | LINE_STAT_UNTRACKED => io_run(io, IO_WR, Some(&repo().exec_dir[..]), &[], &others_argv),

        _ => die!("line type %d not handled in switch", type_.0),
    }
}

/// The `io_printf()` size limit: the text appended to `out` since `start` must fit a
/// `char[SIZEOF_STR]`, else it is dropped (C: nothing is written and the call fails).
#[inline]
fn status_update_printf(out: &mut BString, start: usize) -> bool {
    if out.len() - start >= SIZEOF_STR {
        out.truncate(start);
        return false;
    }
    true
}

/// C `status_update_write(io, status, type)`.  The text is appended to `out` instead of
/// being written entry by entry; the callers write it to the io in large pieces.
fn status_update_write(out: &mut BString, status: &StatusRef, type_: LineType) -> bool {
    match type_ {
        LINE_STAT_STAGED => {
            /* A rename or copy also added the new path; mode 0 removes it. */
            if status.status == b'R' || status.status == b'C' {
                let start = out.len();

                bwrite!(*out, "0 %s\t%s%c", null_id(), status.new_name, 0);
                if !status_update_printf(out, start) {
                    return false;
                }
                /* The source of a copy is its own entry; leave it. */
                if status.status == b'C' {
                    return true;
                }
            }
            let start = out.len();

            bwrite!(*out, "%06o %s\t%s%c", status.old_mode, status.old_rev, status.old_name, 0);
            status_update_printf(out, start)
        }

        LINE_STAT_UNSTAGED | LINE_STAT_UNTRACKED => {
            let start = out.len();

            out.extend_from_slice(status.new_name);
            out.push(0);
            status_update_printf(out, start)
        }

        _ => die!("line type %d not handled in switch", type_.0),
    }
}

fn status_is_untracked_dir(status: &StatusRef, type_: LineType) -> bool {
    let name = status.new_name;

    type_ == LINE_STAT_UNTRACKED && suffixcmp(name, name.len() as i32, b"/") == 0
}

fn status_update_file_ref(status: &StatusRef, type_: LineType) -> bool {
    let name = status.new_name;
    let mut io = Io::new();
    let mut out = BString::new();

    if status_is_untracked_dir(status, type_) {
        let add_argv = argv!["git", "add", "--", name];

        return io_run_bg(&add_argv, Some(&repo().exec_dir[..]));
    }

    if !status_update_prepare(&mut io, type_) {
        return false;
    }

    let mut result = status_update_write(&mut out, status, type_);
    if !out.is_empty() && !io_write(&mut io, &out) {
        result = false;
    }
    io_done(&mut io) && result
}

pub fn status_update_file(status: &mut Status, type_: LineType) -> bool {
    status_update_file_ref(&StatusRef::new(status), type_)
}

/// Pending `git update-index` input is written once it reaches this size.
const STATUS_UPDATE_BUFFER: usize = 64 * 1024;

pub fn status_update_files(mut view: V, line: usize) -> bool {
    let mut buf = BString::new();
    let mut io = Io::new();
    let mut out = BString::new();
    let mut result = true;
    let mut written = true;
    let mut files: i64 = 0;
    let mut line = line;

    /* Stage collapsed directories before opening the update-index batch. */
    let mut pos = line;
    while line_has_data(view, pos) {
        let status = StatusRef::from_line(view, pos);
        let type_ = view.line[pos].type_;

        if status_is_untracked_dir(&status, type_) {
            if !status_update_file_ref(&status, type_) {
                return false;
            }
        } else {
            files += 1;
        }
        pos += 1;
    }

    if files == 0 {
        return true;
    }

    if !status_update_prepare(&mut io, view.line[line].type_) {
        return false;
    }

    string_ncopy(&mut buf, SIZEOF_REF, &view.ref_);
    let (cursor_y, cursor_x) = get_cursor_pos();
    let mut file: i64 = 0;
    let mut done: i64 = 5;
    while result && file < files {
        let status = StatusRef::from_line(view, line);
        let type_ = view.line[line].type_;

        line += 1;
        if status_is_untracked_dir(&status, type_) {
            continue;
        }

        let almost_done = file * 100 / files;
        if almost_done > done && view_is_displayed(view) {
            done = almost_done;
            string_format!(view.ref_, SIZEOF_REF, "updating file %d of %d (%d%% done)", file, files, done);
            update_view_title(view);
            set_cursor_pos(cursor_y, cursor_x);
            doupdate();
        }
        result = status_update_write(&mut out, &status, type_);
        if out.len() >= STATUS_UPDATE_BUFFER {
            written = io_write(&mut io, &out);
            out.clear();
            if !written {
                break;
            }
        }
        file += 1;
    }
    if written && !out.is_empty() {
        written = io_write(&mut io, &out);
    }
    string_ncopy(&mut view.ref_, SIZEOF_REF, &buf);

    io_done(&mut io) && result && written
}

#[cold]
#[inline(never)]
fn status_update(mut view: V) -> bool {
    let line = view.pos.lineno;

    if !view_has_line(view, line) {
        return false;
    }

    let type_ = view.line[line].type_;

    if !view.line[line].has_data() {
        if status_has_none(view, line) {
            report!("Nothing to update");
            return false;
        }

        if !status_update_files(view, line + 1) {
            report!("Failed to update file status");
            return false;
        }
    } else if !status_update_file_ref(&StatusRef::from_line(view, line), type_) {
        report!("Failed to update file status");
        return false;
    }

    if !*SHOW_UNTRACKED_ONLY.get() && type_ != LINE_STAT_STAGED && !*NO_FILES_STAGED.get() {
        view.pos.lineno += 1;
    }

    true
}

pub fn status_revert(status: Option<&mut Status>, type_: LineType, has_none: bool) -> bool {
    let status = match status {
        Some(status) if type_ == LINE_STAT_UNSTAGED => status,
        _ => {
            if type_ == LINE_STAT_STAGED {
                report!("Cannot revert changes to staged files");
            } else if type_ == LINE_STAT_UNTRACKED {
                report!("Cannot revert changes to untracked files");
            } else if has_none {
                report!("Nothing to revert");
            } else {
                report!("Cannot revert changes to multiple files");
            }
            return false;
        }
    };

    if prompt_yesno(b"Are you sure you want to revert changes?") {
        let mut mode: BString = b"100644".to_vec();
        let exec_dir = repo().exec_dir.clone();
        let old_name = cstr(&status.old.name);

        if status.status == b'U' {
            let force_remove = status.old.mode == 0 && status.new.mode == 0;

            string_format!(mode, 10, "%5o", status.old.mode);

            let reset = if force_remove {
                let reset_argv = argv!["git", "update-index", "--force-remove", old_name];

                io_run_fg(&reset_argv, Some(&exec_dir[..]), -1)
            } else {
                let reset_argv = argv!["git", "update-index", "--cacheinfo", &mode, &status.old.rev, old_name];

                io_run_fg(&reset_argv, Some(&exec_dir[..]), -1)
            };

            if !reset {
                return false;
            }
            if force_remove {
                return true;
            }
        }

        /* Only a path added with `git add --intent-to-add` is an unstaged addition.  Its
         * index entry is a placeholder, and checking that out would replace the file with
         * an empty one: take back the intent instead, the file becomes untracked again. */
        if status.status == b'A' {
            let remove_argv = argv!["git", "update-index", "--force-remove", "--", old_name];

            return io_run_fg(&remove_argv, Some(&exec_dir[..]), -1);
        }

        let checkout_argv = argv!["git", "checkout", "--", old_name];

        return io_run_fg(&checkout_argv, Some(&exec_dir[..]), -1);
    }

    false
}

#[cold]
#[inline(never)]
fn open_mergetool(file: &[u8]) {
    let mergetool_argv = argv!["git", "mergetool", file];
    let exec_dir = repo().exec_dir.clone();

    open_external_viewer(&mergetool_argv, Some(&exec_dir[..]), false, true, false, true, true, b"");
}

/// `status_ops.request`: Handle a request for the selected line.
fn status_request(view: V, request: Request, line: usize) -> Request {
    let has_status = view.line[line].has_data();
    let type_ = view.line[line].type_;

    match request {
        REQ_STATUS_UPDATE => {
            if !status_update(view) {
                return REQ_NONE;
            }
        }

        REQ_STATUS_REVERT => {
            let mut status = if has_status { Some(status_from_line(view, line)) } else { None };

            if !status_revert(status.as_mut(), type_, status_has_none(view, line)) {
                return REQ_NONE;
            }
        }

        REQ_STATUS_MERGE => {
            if !has_status || StatusRef::from_line(view, line).status != b'U' {
                report!("Merging only possible for files with unmerged status ('U').");
                return REQ_NONE;
            }
            let name = StatusRef::from_line(view, line).new_name.to_vec();

            open_mergetool(&name);
        }

        REQ_EDIT => {
            if !has_status {
                return request;
            }
            if StatusRef::from_line(view, line).status == b'D' {
                report!("File has been deleted.");
                return REQ_NONE;
            }
            let name = StatusRef::from_line(view, line).new_name.to_vec();

            open_editor(&name, 0);
        }

        REQ_VIEW_BLAME => {
            if type_ == LINE_STAT_UNTRACKED || !has_status {
                report!("Nothing to blame here");
                return REQ_NONE;
            }
            view.env().ref_.clear();
            return request;
        }

        REQ_ENTER => {
            /* After returning the status view has been split to
             * show the stage view. No further reloading is
             * necessary. */
            return status_enter(view, line, if view_is_displayed(view) { OPEN_SPLIT } else { OPEN_DEFAULT });
        }

        REQ_VIEW_DIFF | REQ_VIEW_STAGE => return status_enter(view, line, OPEN_DEFAULT),

        REQ_REFRESH => {
            /* Load the current branch information and then the view. */
            load_repo_head();
        }

        _ => return request,
    }

    if *SHOW_UNTRACKED_ONLY.get() && view.parent == Some(main_view()) && !main_status_exists(main_view(), LINE_STAT_UNTRACKED) {
        return REQ_VIEW_CLOSE;
    }

    refresh_view(view);

    REQ_NONE
}

/// C `status_stage_info_()` on the parts of a status: `has_status` is `status != NULL`.
/// (Formats straight into `buf`: this runs for every selected line of the status and main
/// views.)
fn status_stage_info_parts(buf: &mut BString, bufsize: usize, type_: LineType, has_status: bool, status: u8, file: &[u8]) -> bool {
    let file = if has_status { cstr(file) } else { b"" };
    let (info, with_file): (&str, bool) = match type_ {
        LINE_STAT_STAGED => {
            if has_status && status != 0 {
                ("Staged changes to ", true)
            } else {
                ("Staged changes", false)
            }
        }

        LINE_STAT_UNSTAGED => {
            if has_status && status != 0 {
                ("Unstaged changes to ", true)
            } else {
                ("Unstaged changes", false)
            }
        }

        LINE_STAT_UNTRACKED => ("Untracked file ", true),

        /* LINE_HEADER and everything else */
        _ => ("", false),
    };

    /* string_nformat(buf, bufsize, NULL, info, file) */
    if bufsize == 0 {
        return false;
    }
    buf.clear();
    buf.extend_from_slice(info.as_bytes());
    if with_file {
        buf.extend_from_slice(file);
    }
    buf.truncate(bufsize - 1);
    true
}

/// C `status_stage_info_(buf, bufsize, type, status)`; `status` `None` is C `NULL`.
pub fn status_stage_info_(buf: &mut BString, bufsize: usize, type_: LineType, status: Option<&Status>) -> bool {
    match status {
        Some(status) => status_stage_info_parts(buf, bufsize, type_, true, status.status, &status.new.name),
        None => status_stage_info_parts(buf, bufsize, type_, false, 0, b""),
    }
}

/// `status_stage_info(buf, type, status)` for a `buf` that is a `char[SIZEOF_REF]` in C
/// (`view->ref`): pass the C array size explicitly.
#[inline]
pub fn status_stage_info(buf: &mut BString, bufsize: usize, type_: LineType, status: Option<&Status>) -> bool {
    status_stage_info_(buf, bufsize, type_, status)
}

/// `status_ops.select`: Select a line.
fn status_select(mut view: V, line: usize) {
    let has_status = view.line[line].has_data();
    let mut file: BString = b"all files".to_vec();
    let mut line = line;
    let text: Option<&str>;
    let key;

    let (status, name): (u8, &[u8]) = if has_status {
        let status = StatusRef::from_line(view, line);

        (status.status, status.new_name)
    } else {
        (0, &b""[..])
    };

    if has_status && !string_format!(file, SIZEOF_STR, "'%s'", name) {
        return;
    }

    if !has_status && line_type(view, line + 1) == LINE_STAT_NONE {
        line += 1;
    }

    let type_ = view.line[line].type_;

    match type_ {
        LINE_STAT_STAGED => text = Some("Press %s to unstage %s for commit"),

        LINE_STAT_UNSTAGED => text = Some("Press %s to stage %s for commit"),

        LINE_STAT_UNTRACKED => text = Some("Press %s to stage %s for addition"),

        _ => text = None,
    }

    let text = if has_status && status == b'U' {
        key = get_view_key(view, REQ_STATUS_MERGE);
        Some("Press %s to resolve conflict in %s")
    } else {
        key = get_view_key(view, REQ_STATUS_UPDATE);
        text
    };

    match text {
        Some(text) => string_format!(view.ref_, SIZEOF_REF, text, key, file),
        None => string_format!(view.ref_, SIZEOF_REF, "Nothing to update"),
    };

    let env = view.env();

    status_stage_info_parts(&mut env.status, SIZEOF_STR, type_, has_status, status, name);
    if has_status {
        string_ncopy(&mut env.file, SIZEOF_STR, name);
        env.blob.clear();
    }
}

/// `status_ops`
pub static STATUS_OPS: ViewOps = ViewOps {
    type_: "file",
    id: OpsId::None,
    flags: ViewFlag(VIEW_CUSTOM_STATUS.0 | VIEW_SEND_CHILD_ENTER.0 | VIEW_STATUS_LIKE.0 | VIEW_FILE_FILTER.0 | VIEW_REFRESH.0),
    private_new: None,
    open: status_open,
    read: None,
    draw: crate::draw::view_column_draw,
    request: status_request,
    grep: crate::view::view_column_grep,
    select: status_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::FILE_NAME) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::STATUS),
    get_column_data: Some(status_get_column_data),
};

/// `DEFINE_VIEW(status)`: `struct view status_view`.
pub static STATUS_VIEW: Global<View> = Global::new(View::new("status", &STATUS_OPS));

/// `&status_view`
#[inline]
pub fn status_view() -> V {
    V::from_global(&STATUS_VIEW)
}
