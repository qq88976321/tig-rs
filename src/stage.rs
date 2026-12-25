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

//! stage.c / stage.h — the stage view.

use crate::argv::DIFF_ARGS;
use crate::diff::{
    diff_common_edit, diff_common_enter, diff_common_read, diff_common_select, diff_done_highlight, diff_get_lineno, diff_get_pathname,
    diff_init_highlight, diff_restore_line, diff_save_line, set_file_lineno, shows_file_line_numbers, DiffState,
};
use crate::display::{open_editor, view_is_displayed};
use crate::draw::redraw_view;
use crate::io::{default_encoding, encoding_arg, get_path_encoding, io_done, io_get, io_run, io_run_buf, io_write, Io, IO_RD, IO_WR};
use crate::keys::get_view_key;
use crate::line::*;
use crate::main_view::{main_status_exists, main_view};
use crate::options::{diff_context_arg, diff_order_arg, diff_prefix_arg, ignore_space_arg, opt, word_diff_arg};
use crate::pager::pager_common_read;
use crate::parse::{parse_chunk_header, ChunkHeader};
use crate::prompt::prompt_yesno;
use crate::refdb::{is_initial_commit, load_refs};
use crate::repo::repo;
use crate::request::*;
use crate::search::reset_search;
use crate::status::{status_exists, status_get_diff, status_revert, status_stage_info, status_update_file, status_update_files, status_view, Status};
use crate::string::{cstr, strcmp, string_ncopy, BString};
use crate::tig::{SIZEOF_REF, SIZEOF_STR};
use crate::types::ViewColumnType;
use crate::util::{Global, StatusCode, SUCCESS};
use crate::view::*;
use crate::watch::*;
use crate::wrap::wrapped_line_start;

static STAGE_STATUS: Global<Status> = Global::new(Status::new());
/// C `static enum line_type stage_line_type`; zero (`LineType(0)`) means "no stage content".
static STAGE_LINE_TYPE: Global<LineType> = Global::new(LineType(0));

/// C `stage_line_type`.
#[inline]
fn stage_line_type() -> LineType {
    *STAGE_LINE_TYPE.get()
}

/// C `update_t`.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UpdateT {
    UPDATE_NORMAL,
    UPDATE_SINGLE_LINE,
    UPDATE_PART,
    /// Not in C: the diff header of a file without chunks (`chunk` is the header line).
    UPDATE_HEADER,
}
use UpdateT::*;

/// C `open_stage_view(prev, status, type, flags)`; `status` `None` is C `NULL`.
#[inline(never)]
pub fn open_stage_view(prev: Option<V>, status: Option<&Status>, type_: LineType, flags: OpenFlags) {
    if type_ != LineType(0) {
        *STAGE_LINE_TYPE.get() = type_;
        match status {
            Some(status) => STAGE_STATUS.get().clone_from(status),
            None => *STAGE_STATUS.get() = Status::new(),
        }
    }

    open_view(prev, stage_view(), flags);
}

/// `struct stage_state`: the stage view's private state.  (Functions shared with the diff
/// view get `&mut state.diff` passed explicitly, as in C.)
#[derive(Debug, Default)]
pub struct StageState {
    pub diff: DiffState,
}

#[inline]
fn stage_diff_done(view: V, line: usize, end: usize) -> bool {
    line >= end || ((view.line[line].type_ == LINE_DIFF_CHUNK || view.line[line].type_ == LINE_DIFF_HEADER) && !view.line[line].wrapped())
}

/* With `wrap-lines` a long diff line is split over several view lines: the first one and
 * its continuation lines, which have the `wrapped` flag set and the same type.  The pieces
 * are consecutive slices of the original text (see add_wrapped_line()), so a patch is
 * rebuilt by joining them, and everything that counts or classifies patch lines looks at
 * the first view line only. */

/// Is `line` a continuation of the view line before it?
#[inline]
fn stage_line_is_wrapped(view: V, line: usize) -> bool {
    line < view.lines() && view.line[line].wrapped()
}

/* The patch for `git apply` is collected in `out` and written to the io in one piece by
 * stage_apply_chunk() (C: two write(2) calls per line).  The bytes are the same, also when
 * one of the functions fails halfway. */

fn stage_diff_write(out: &mut BString, view: V, line: usize, end: usize) -> bool {
    let mut line = line;

    while line < end {
        let text = cstr(box_text(view, line));

        out.extend_from_slice(text);
        line += 1;
        if !stage_line_is_wrapped(view, line) {
            out.push(b'\n');
        }
        if stage_diff_done(view, line, end) {
            break;
        }
    }

    true
}

fn stage_diff_range_write(out: &mut BString, view: V, staged: bool, line: usize, first: usize, last: usize, end: usize) -> bool {
    let write_as_normal = if staged { LINE_DIFF_ADD } else { LINE_DIFF_DEL };
    let ignore = if staged { LINE_DIFF_DEL } else { LINE_DIFF_ADD };
    let mut line = line;
    /* Start of the patch line being written, `None` while skipping an ignored one. */
    let mut start = Some(out.len());

    while line < end {
        let mut prefix: &[u8] = b"";
        let mut data = Some(cstr(box_text(view, line)));
        let type_ = view.line[line].type_;

        if view.line[line].wrapped() {
            /* The rest of the line above: treated like its first part. */
            if start.is_none() {
                data = None;
            }
        } else {
            if line >= first && line <= last {
                /* Write the complete line. */
            } else if type_ == write_as_normal {
                prefix = b" ";
                data = data.map(|data| &data[data.len().min(1)..]);
            } else if type_ == ignore {
                data = None;
            }
            start = data.map(|_| out.len());
        }

        if let (Some(data), Some(start)) = (data, start) {
            out.extend_from_slice(prefix);
            out.extend_from_slice(data);
            /* io_printf(io, "%s%s\n", prefix, data) formats into a char[SIZEOF_STR]. */
            if out.len() - start + 1 >= SIZEOF_STR {
                out.truncate(start);
                return false;
            }
            if !stage_line_is_wrapped(view, line + 1) {
                out.push(b'\n');
            }
        }

        line += 1;
        if stage_diff_done(view, line, end) {
            break;
        }
    }

    true
}

/// `io_printf(io, "@@ -%lu,%lu +%lu,%lu @@\n", ...)`
fn stage_chunk_header_write(out: &mut BString, header: &ChunkHeader) -> bool {
    bwrite!(*out, "@@ -%lu,%lu +%lu,%lu @@\n", header.old.position, header.old.lines, header.new.position, header.new.lines);
    true
}

fn stage_apply_line(out: &mut BString, view: V, diff_hdr: usize, chunk: usize, single: usize, end: usize) -> bool {
    let mut header = ChunkHeader::default();
    let staged = stage_line_type() == LINE_STAT_STAGED;
    let diff: i64 = if view.line[single].type_ == LINE_DIFF_DEL { -1 } else { 1 };

    if !parse_chunk_header(&mut header, box_text(view, chunk)) {
        return false;
    }

    if staged {
        header.old.lines = header.new.lines.wrapping_sub(diff as u64);
    } else {
        header.new.lines = header.old.lines.wrapping_add(diff as u64);
    }

    stage_diff_write(out, view, diff_hdr, chunk)
        && stage_chunk_header_write(out, &header)
        && stage_diff_range_write(out, view, staged, chunk + 1, single, single, end)
}

fn stage_apply_part(out: &mut BString, view: V, diff_hdr: usize, chunk: usize, current: usize, end: usize) -> bool {
    let mut header = ChunkHeader::default();
    let staged = stage_line_type() == LINE_STAT_STAGED;
    let mut diff: i64 = 0;

    if !parse_chunk_header(&mut header, box_text(view, chunk)) {
        return false;
    }

    /* find beginning of the partial chunk */
    let mut first: Option<usize> = None;
    for line in chunk..current {
        let type_ = view.line[line].type_;
        let change = type_ == LINE_DIFF_DEL || type_ == LINE_DIFF_ADD;

        if first.is_none() && change {
            first = Some(line);
        } else if first.is_some() && !change {
            first = None;
        }
    }
    let first = first.unwrap_or(current);
    /* find the end of the partial chunk */
    let mut last = first;
    for line in first..end {
        let type_ = view.line[line].type_;

        if view.line[line].wrapped() {
            /* Counted with its first part. */
        } else if type_ == LINE_DIFF_DEL {
            last = line;
            diff -= 1;
        } else if type_ == LINE_DIFF_ADD {
            last = line;
            diff += 1;
        } else if type_ == LINE_DIFF_NO_NEWLINE {
            last = line;
        } else {
            break;
        }
    }
    if staged {
        header.old.lines = header.new.lines.wrapping_sub(diff as u64);
    } else {
        header.new.lines = header.old.lines.wrapping_add(diff as u64);
    }

    stage_diff_write(out, view, diff_hdr, chunk)
        && stage_chunk_header_write(out, &header)
        && stage_diff_range_write(out, view, staged, chunk + 1, first, last, end)
}

fn stage_apply_chunk(view: V, chunk: usize, single: Option<usize>, revert: bool, update_type: UpdateT) -> bool {
    let mut apply_argv: [&[u8]; 7] = [b"git", b"apply", b"--whitespace=nowarn", b"", b"", b"", b""];
    let mut io = Io::new();
    let mut argc = 3;

    let Some(diff_hdr) = find_prev_line_by_type(view, chunk, LINE_DIFF_HEADER) else {
        return false;
    };
    let diff_hdr = wrapped_line_start(view, diff_hdr);

    if opt().diff_noprefix {
        apply_argv[argc] = b"-p0";
        argc += 1;
    }
    if !revert {
        apply_argv[argc] = b"--cached";
        argc += 1;
    }
    if revert || stage_line_type() == LINE_STAT_STAGED {
        apply_argv[argc] = b"-R";
        argc += 1;
    }
    apply_argv[argc] = b"-";
    argc += 1;
    if !io_run(&mut io, IO_WR, Some(&repo().exec_dir[..]), &[], &apply_argv[..argc]) {
        return false;
    }

    let end = view.lines();
    let mut out = BString::new();
    let mut ok = match update_type {
        UPDATE_SINGLE_LINE => stage_apply_line(&mut out, view, diff_hdr, chunk, single.unwrap_or(chunk), end),
        UPDATE_PART => stage_apply_part(&mut out, view, diff_hdr, chunk, single.unwrap_or(chunk), end),
        UPDATE_NORMAL => stage_diff_write(&mut out, view, diff_hdr, chunk) && stage_diff_write(&mut out, view, chunk, end),
        UPDATE_HEADER => stage_diff_write(&mut out, view, diff_hdr, end),
    };

    if !out.is_empty() && !io_write(&mut io, &out) {
        ok = false;
    }

    io_done(&mut io) && ok
}

/// The diff header line of the file that `line` belongs to, if the diff of that file has no
/// chunks: an empty file that was added or deleted, a pure rename or copy, a mode change.
/// The stage view cannot update those chunk by chunk; their header alone is a complete patch.
fn stage_chunkless_file(view: V, line: usize) -> Option<usize> {
    let header = wrapped_line_start(view, find_prev_line_by_type(view, line, LINE_DIFF_HEADER)?);
    let mut pos = header + 1;

    while pos < view.lines() {
        let type_ = view.line[pos].type_;

        if type_ == LINE_DIFF_CHUNK {
            return None;
        }
        if type_ == LINE_DIFF_HEADER && !view.line[pos].wrapped() {
            break;
        }
        pos += 1;
    }

    Some(header)
}

fn stage_update_files(view: V, type_: LineType) -> bool {
    if view.parent != Some(status_view()) {
        let mut updated = false;
        let mut line = 0;

        while let Some(chunk) = find_next_line_by_type(view, line, LINE_DIFF_CHUNK) {
            if !stage_apply_chunk(view, chunk, None, false, UPDATE_NORMAL) {
                report!("Failed to apply chunk");
                return false;
            }
            updated = true;
            line = chunk + 1;
        }

        /* Files without chunks. */
        line = 0;
        while let Some(header) = find_next_line_by_type(view, line, LINE_DIFF_HEADER) {
            line = header + 1;
            if view.line[header].wrapped() || stage_chunkless_file(view, header).is_none() {
                continue;
            }
            if !stage_apply_chunk(view, header, None, false, UPDATE_HEADER) {
                report!("Failed to update file");
                return false;
            }
            updated = true;
        }

        return updated;
    }

    let view = status_view();
    match find_next_line_by_type(view, 0, type_) {
        Some(line) => status_update_files(view, line + 1),
        None => false,
    }
}

fn stage_update(mut view: V, line: usize, update_type: UpdateT) -> bool {
    let mut chunk = None;

    let mut header = None;

    if !is_initial_commit() && stage_line_type() != LINE_STAT_UNTRACKED {
        chunk = find_prev_line_by_type(view, line, LINE_DIFF_CHUNK);
        /* In a diff of several files, a file without chunks is updated through its
         * header; the chunk found above would be the one of another file. */
        if STAGE_STATUS.get().status == 0 {
            header = stage_chunkless_file(view, line);
        }
    }

    if let Some(header) = header {
        if !stage_apply_chunk(view, header, None, false, UPDATE_HEADER) {
            report!("Failed to update file");
            return false;
        }
    } else if let Some(chunk) = chunk {
        if !stage_apply_chunk(view, chunk, Some(line), false, update_type) {
            report!("Failed to apply chunk");
            return false;
        }
    } else if STAGE_STATUS.get().status == 0 {
        if !stage_update_files(view, stage_line_type()) {
            report!("Failed to update files");
            return false;
        }
    } else if !status_update_file(STAGE_STATUS.get(), stage_line_type()) {
        report!("Failed to update file");
        return false;
    }

    watch_apply(&mut view.watch, WATCH_INDEX);

    true
}

#[cold]
#[inline(never)]
fn stage_revert(view: V, line: usize) -> bool {
    let mut chunk = None;

    if !is_initial_commit() && stage_line_type() == LINE_STAT_UNSTAGED {
        chunk = find_prev_line_by_type(view, line, LINE_DIFF_CHUNK);
    }

    if let Some(chunk) = chunk {
        if !prompt_yesno(b"Are you sure you want to revert changes?") {
            return false;
        }

        if !stage_apply_chunk(view, chunk, None, true, UPDATE_NORMAL) {
            report!("Failed to revert chunk");
            return false;
        }
        true
    } else {
        let stage_status = STAGE_STATUS.get();

        status_revert(if stage_status.status != 0 { Some(stage_status) } else { None }, stage_line_type(), false)
    }
}

/// C `stage_insert_chunk(view, header, from, to, last_unchanged_line)`; `to` and
/// `last_unchanged_line` are `None` (C `NULL`) for the last chunk.
fn stage_insert_chunk(mut view: V, header: &ChunkHeader, from: usize, to: Option<usize>, last_unchanged_line: Option<usize>) -> Option<usize> {
    let id = view.line[from].data;
    let cells = vec![BoxCell::new(LINE_DIFF_CHUNK, 0); view.boxes.cell_count(id)];

    view.boxes.set_cells(id, &cells);

    if !append_line_format!(view, from, "@@ -%lu,%lu +%lu,%lu @@", header.old.position, header.old.lines, header.new.position, header.new.lines) {
        return None;
    }

    let Some(to_lineno) = to else {
        return Some(from);
    };
    let mut from_lineno = last_unchanged_line.unwrap_or(to_lineno);
    let mut after_lineno = to_lineno;

    // Next diff chunk line
    add_line_text_at(view, after_lineno, b"", LINE_DIFF_CHUNK, 1)?;
    after_lineno += 1;

    /* The text has to be copied out of the box store before it is added to it again. */
    let mut text = BString::new();

    while from_lineno < to_lineno {
        let line = from_lineno;
        let type_ = view.line[line].type_;
        let wrapped = view.line[line].wrapped();

        from_lineno += 1;
        text.clear();
        text.extend_from_slice(box_text(view, line));

        let copy = add_line_text_at(view, after_lineno, &text, type_, 1)?;
        view.line[copy].wrappable = view.line[line].wrappable;
        if shows_file_line_numbers(view) {
            let file_lineno = view.boxes.file_lineno(view.line[line].data);

            set_file_lineno(view, copy, file_lineno);
        }
        if wrapped {
            view.line[copy].set_wrapped(true);
        }
        after_lineno += 1;
    }

    Some(after_lineno)
}

fn stage_split_chunk(view: V, chunk_start: Option<usize>) {
    let mut header = ChunkHeader::default();
    let mut last_changed_line: Option<usize> = None;
    let mut last_unchanged_line: Option<usize> = None;
    let mut chunks = 0;

    let mut chunk_start = match chunk_start {
        Some(chunk_start) if parse_chunk_header(&mut header, box_text(view, chunk_start)) => chunk_start,
        _ => {
            report!("Failed to parse chunk header");
            return;
        }
    };

    header.old.lines = 0;
    header.new.lines = 0;

    let mut pos = chunk_start + 1;
    while view_has_line(view, pos) {
        let chunk_line = box_text(view, pos).first().copied().unwrap_or(0);

        if view.line[pos].wrapped() {
            /* The rest of a wrapped line: counted with its first part. */
            pos += 1;
            continue;
        }

        if chunk_line == b'@' || chunk_line == b'\\' {
            break;
        }

        if chunk_line == b' ' {
            header.old.lines += 1;
            header.new.lines += 1;
            /* (NULL compares lower than any line, like `None`.) */
            if last_unchanged_line < last_changed_line {
                last_unchanged_line = Some(pos);
            }
            pos += 1;
            continue;
        }

        if last_changed_line.is_some() && last_changed_line < last_unchanged_line {
            let chunk_start_lineno = pos;
            let diff = (pos - last_unchanged_line.unwrap_or(pos)) as u64;

            let inserted = stage_insert_chunk(view, &header, chunk_start, Some(pos), last_unchanged_line);

            header.old.position = header.old.position.wrapping_add(header.old.lines.wrapping_sub(diff));
            header.new.position = header.new.position.wrapping_add(header.new.lines.wrapping_sub(diff));
            header.old.lines = diff;
            header.new.lines = diff;

            chunk_start = chunk_start_lineno;
            last_changed_line = None;
            last_unchanged_line = None;
            chunks += 1;

            match inserted {
                Some(inserted) => pos = inserted,
                None => {
                    /* C: pos is NULL now, which ends the loop after this iteration. */
                    if chunk_line == b'-' {
                        header.old.lines += 1;
                    } else if chunk_line == b'+' {
                        header.new.lines += 1;
                    }
                    break;
                }
            }
        }

        if chunk_line == b'-' {
            header.old.lines += 1;
            last_changed_line = Some(pos);
        } else if chunk_line == b'+' {
            header.new.lines += 1;
            last_changed_line = Some(pos);
        }
        pos += 1;
    }

    if chunks != 0 {
        stage_insert_chunk(view, &header, chunk_start, None, None);
        redraw_view(view);
        reset_search(view);
        report!("Split the chunk in %d", chunks + 1);
    } else {
        report!("The chunk cannot be split");
    }
}

#[cold]
#[inline(never)]
fn stage_exists(view: V, status: &Status, type_: LineType) -> bool {
    let Some(parent) = view.parent else {
        return false;
    };

    if parent == status_view() {
        return status_exists(parent, Some(status), type_);
    }

    if parent == main_view() {
        return main_status_exists(parent, type_);
    }

    false
}

#[cold]
#[inline(never)]
fn find_deleted_line_in_head(view: V, line: usize) -> bool {
    let mut io = Io::new();
    let mut file_status = Status::new();
    let mut line_number: u64 = 0;
    let mut bias_by_staged_changes: i64 = 0;
    let mut buf = BString::new();
    let env = view.env();
    let env_file: BString = cstr(&env.file).to_vec();
    let exec_dir = repo().exec_dir.clone();
    /* C: file_in_head is view->env->file or file_status.old.name. */
    let mut file_in_head: Option<BString> = None;
    let mut file_in_head_is_env_file = false;
    let ls_tree_argv = argv!["git", "ls-tree", "-z", "HEAD", &env_file];

    if view.line[line].type_ != LINE_DIFF_DEL {
        return false;
    }

    // Check if the file exists in HEAD.
    io_run_buf(&ls_tree_argv, &mut buf, SIZEOF_STR, Some(&exec_dir[..]), false);
    if !cstr(&buf).is_empty() {
        file_in_head = Some(env_file.clone());
        file_in_head_is_env_file = true;
    } else {
        // The file might might be renamed in the index. Find its old name.
        let diff_index_argv = argv!["git", "diff-index", "--cached", "-C", "--diff-filter=ACR", "-z", "HEAD"];

        if !io_run(&mut io, IO_RD, Some(&exec_dir[..]), &[], &diff_index_argv) || io.status != 0 {
            return false;
        }
        loop {
            let Some(buffer) = io_get(&mut io, 0, true) else {
                break;
            };
            if !status_get_diff(&mut file_status, buffer) {
                io_done(&mut io);
                return false;
            }
            if file_status.status != b'A' {
                let Some(buffer) = io_get(&mut io, 0, true) else {
                    io_done(&mut io);
                    return false;
                };
                string_ncopy(&mut file_status.old.name, SIZEOF_STR, buffer);
            }
            let Some(buffer) = io_get(&mut io, 0, true) else {
                io_done(&mut io);
                return false;
            };
            string_ncopy(&mut file_status.new.name, SIZEOF_STR, buffer);
            if strcmp(&file_status.new.name, &env_file) != 0 {
                continue;
            }
            // Quit if the file does not exist in HEAD.
            if file_status.status == b'A' {
                io_done(&mut io);
                return false;
            }
            file_in_head = Some(file_status.old.name.clone());
            break;
        }
        /* (C leaves this io open; closing it has no visible effect.) */
        io_done(&mut io);
    }

    let Some(file_in_head) = file_in_head else {
        return false;
    };

    // We want to compute the line number in HEAD. The current view is a diff
    // of (un)staged changes on top of HEAD.
    let mut line_number_in_head = diff_get_lineno(view, line, /*old=*/ true) as u64;

    // When looking at staged changes, we already have the correct
    // line number in HEAD.
    if stage_line_type() != LINE_STAT_STAGED {
        // If we are in an unstaged diff, we also need to take into
        // account the staged changes to this file, since they happened
        // between HEAD and our diff.
        let file_in_head_pathspec = bformat!("HEAD:%s", file_in_head);
        let file_in_index_pathspec = bformat!(":%s", env_file);
        let diff_argv = argv!["git", "diff", &file_in_head_pathspec, &file_in_index_pathspec, "--no-color"];

        if !io_run(&mut io, IO_RD, Some(&exec_dir[..]), &[], &diff_argv) || io.status != 0 {
            return false;
        }
        // line_number_in_head is still the line number in the staged
        // version of the file. Go through the staged changes up to our
        // line number and count the additions and deletions on the way,
        // to compute the line number before the staged changes.
        while line_number < line_number_in_head {
            let Some(buffer) = io_get(&mut io, b'\n', true) else {
                break;
            };
            let buffer = cstr(buffer);
            let type_ = get_line_type(buffer);

            if type_ == LINE_DIFF_CHUNK {
                let mut header = ChunkHeader::default();

                if !parse_chunk_header(&mut header, buffer) {
                    io_done(&mut io);
                    return false;
                }
                line_number = header.new.position;
                continue;
            }
            if line_number == 0 {
                continue;
            }
            if type_ == LINE_DIFF_DEL {
                bias_by_staged_changes -= 1;
                continue;
            }
            if type_ == LINE_DIFF_ADD {
                bias_by_staged_changes += 1;
            }
            line_number += 1;
        }
        /* (C leaves this io open; closing it has no visible effect.) */
        io_done(&mut io);

        line_number_in_head = line_number_in_head.wrapping_sub(bias_by_staged_changes as u64);
    }

    if !file_in_head_is_env_file {
        string_ncopy(&mut env.file, SIZEOF_STR, &file_in_head);
    }
    env.goto_lineno = line_number_in_head;
    true
}

/// `stage_ops.request`: Handle a request for the selected line.
fn stage_request(view: V, request: Request, line: usize) -> Request {
    let line_type = view.line[line].type_;
    let env = view.env();

    match request {
        REQ_STATUS_UPDATE => {
            if !stage_update(view, line, UPDATE_NORMAL) {
                return REQ_NONE;
            }
        }

        REQ_STATUS_REVERT => {
            if !stage_revert(view, line) {
                return REQ_NONE;
            }
        }

        REQ_STAGE_UPDATE_LINE => {
            if stage_line_type() == LINE_STAT_UNTRACKED || STAGE_STATUS.get().status == b'A' {
                report!("Staging single lines is not supported for new files");
                return REQ_NONE;
            }
            if line_type != LINE_DIFF_DEL && line_type != LINE_DIFF_ADD {
                report!("Please select a change to stage");
                return REQ_NONE;
            }
            if !stage_update(view, wrapped_line_start(view, line), UPDATE_SINGLE_LINE) {
                return REQ_NONE;
            }
        }

        REQ_STAGE_UPDATE_PART => {
            if stage_line_type() == LINE_STAT_UNTRACKED || STAGE_STATUS.get().status == b'A' {
                report!("Staging partial chunks is not supported for new files");
                return REQ_NONE;
            }
            if line_type != LINE_DIFF_DEL && line_type != LINE_DIFF_ADD {
                report!("Please select a change to stage");
                return REQ_NONE;
            }
            if !stage_update(view, wrapped_line_start(view, line), UPDATE_PART) {
                return REQ_NONE;
            }
        }

        REQ_STAGE_SPLIT_CHUNK => {
            let chunk = if stage_line_type() == LINE_STAT_UNTRACKED { None } else { find_prev_line_by_type(view, line, LINE_DIFF_CHUNK) };

            if chunk.is_none() {
                report!("No chunks to split in sight");
                return REQ_NONE;
            }
            stage_split_chunk(view, chunk);
            return REQ_NONE;
        }

        REQ_EDIT => {
            if cstr(&STAGE_STATUS.get().new.name).is_empty() {
                return diff_common_edit(view, request, line);
            }

            if STAGE_STATUS.get().status == b'D' {
                report!("File has been deleted.");
                return REQ_NONE;
            }

            let name = STAGE_STATUS.get().new.name.clone();

            if stage_line_type() == LINE_STAT_UNTRACKED {
                open_editor(&name, (line + 1) as u32);
            } else {
                open_editor(&name, diff_get_lineno(view, line, false));
            }
        }

        REQ_REFRESH => {
            /* Reload everything(including current branch information) ... */
            load_refs(true);
        }

        REQ_VIEW_BLAME => {
            if stage_line_type() == LINE_STAT_UNTRACKED {
                report!("Nothing to blame here");
                return REQ_NONE;
            }

            if !cstr(&STAGE_STATUS.get().new.name).is_empty() {
                string_ncopy(&mut env.file, SIZEOF_STR, &STAGE_STATUS.get().new.name);
            } else if let Some(file) = diff_get_pathname(view, line, false) {
                string_ncopy(&mut env.file, SIZEOF_STR, file);
            }

            env.ref_.clear();
            if find_deleted_line_in_head(view, line) {
                string_ncopy(&mut env.ref_, SIZEOF_STR, b"HEAD");
            } else {
                env.goto_lineno = diff_get_lineno(view, line, false) as u64;
            }
            if env.goto_lineno > 0 {
                env.goto_lineno -= 1;
            }
            return request;
        }

        REQ_VIEW_BLOB => {
            env.goto_lineno = diff_get_lineno(view, line, true) as u64;
            if env.goto_lineno > 0 {
                env.goto_lineno -= 1;
            }
            return request;
        }

        REQ_VIEW_CLOSE | REQ_VIEW_CLOSE_NO_QUIT => {
            *STAGE_LINE_TYPE.get() = LineType(0);
            return request;
        }

        REQ_ENTER => return diff_common_enter(view, request, line),

        _ => return request,
    }

    /* Check whether the staged entry still exists, and close the
     * stage view if it doesn't. */
    if view.parent.is_some() && !stage_exists(view, STAGE_STATUS.get(), stage_line_type()) {
        *STAGE_LINE_TYPE.get() = LineType(0);
        return if view.parent == Some(status_view()) && view_is_displayed(status_view()) {
            view_request(view.parent, REQ_ENTER)
        } else {
            REQ_VIEW_CLOSE
        };
    } else if stage_line_type() == LINE_STAT_UNTRACKED {
        return REQ_VIEW_CLOSE;
    }

    refresh_view(view);

    REQ_NONE
}

/// `stage_ops.select`: Select a line.
fn stage_select(view: V, line: usize) {
    let changes_msg: Option<&[u8]> = if stage_line_type() == LINE_STAT_STAGED {
        Some(b"Staged changes")
    } else if stage_line_type() == LINE_STAT_UNSTAGED {
        Some(b"Unstaged changes")
    } else {
        None
    };

    diff_common_select(view, line, changes_msg);
}

/// The target of the untracked path `name` (relative to `dir`) if it is a symbolic link.
#[cold]
#[inline(never)]
fn stage_read_symlink(dir: &[u8], name: &[u8]) -> Option<BString> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let mut path = cstr(dir).to_vec();

    path.extend_from_slice(name);
    std::fs::read_link(std::ffi::OsStr::from_bytes(&path)).ok().map(|target| target.into_os_string().into_vec())
}

/// `stage_ops.open`: Open and read in all view content.
fn stage_open(mut view: V, flags: OpenFlags) -> StatusCode {
    /* The names are copied: the arrays below must not point into data that the calls
     * further down may reach. */
    let stage_status = STAGE_STATUS.get().clone();
    let old_name = cstr(&stage_status.old.name);
    let new_name = cstr(&stage_status.new.name);
    let exec_dir = repo().exec_dir.clone();
    let context_arg = diff_context_arg();
    let space_arg = ignore_space_arg();
    let prefix_arg = diff_prefix_arg();
    let word_arg = word_diff_arg();
    let order_arg = diff_order_arg();

    let no_head_diff_argv = GIT_DIFF_STAGED_INITIAL!(encoding_arg(), context_arg, space_arg, new_name);
    let index_show_argv = GIT_DIFF_STAGED!(encoding_arg(), order_arg, context_arg, prefix_arg, space_arg, word_arg, old_name, new_name);
    let files_show_argv = GIT_DIFF_UNSTAGED!(encoding_arg(), order_arg, context_arg, prefix_arg, space_arg, word_arg, old_name, new_name);
    /* Diffs for unmerged entries are empty when passing the new
     * path, so leave out the new path. */
    let files_unmerged_argv = argv![
        "git", "diff-files", encoding_arg(), "--textconv", "--patch-with-stat",
        DIFF_ARGS, context_arg, prefix_arg,
        space_arg, "--", old_name
    ];
    let file_argv = argv![&exec_dir, new_name];
    let argv: &[&[u8]];
    let stage_line_type = stage_line_type();
    let mut symlink: Option<BString> = None;

    if stage_line_type == LineType(0) {
        return error!("No stage content, press %s to open the status view and choose file", get_view_key(view, REQ_VIEW_STATUS));
    }

    view.encoding = None;

    match stage_line_type {
        LINE_STAT_STAGED => {
            watch_register(&mut view.watch, WATCH_INDEX_STAGED);
            if is_initial_commit() {
                argv = &no_head_diff_argv;
            } else {
                argv = &index_show_argv;
            }
        }

        LINE_STAT_UNSTAGED => {
            watch_register(&mut view.watch, WATCH_INDEX_UNSTAGED);
            if stage_status.status != b'U' {
                argv = &files_show_argv;
            } else {
                argv = &files_unmerged_argv;
            }
        }

        LINE_STAT_UNTRACKED => {
            watch_register(&mut view.watch, WATCH_INDEX_UNTRACKED);
            argv = &file_argv;
            view.encoding = get_path_encoding(old_name, default_encoding());
            symlink = stage_read_symlink(&exec_dir, new_name);
        }

        _ => die!("line type %d not handled in switch", stage_line_type.0),
    }

    if !status_stage_info(&mut view.ref_, SIZEOF_REF, stage_line_type, Some(&stage_status)) {
        return error!("Failed to open stage view");
    }

    let state = view.private::<StageState>();

    state.diff.stage = true;

    if stage_line_type != LINE_STAT_UNTRACKED {
        diff_save_line(view, &mut state.diff, flags);
    }

    view.vid.clear();
    if let Some(target) = symlink {
        /* Git would add the link, not the file it points to (which need not exist or be
         * a regular file), so show the link itself.  There is nothing to read. */
        let text = bformat!("symbolic link to %s", target);

        /* As setup_update() does when there is something to read. */
        reset_view(view);
        let id = view.ops.id.get();
        string_ncopy(&mut view.vid, SIZEOF_REF, id);
        if !pager_common_read(view, Some(&text), LINE_DEFAULT, None) {
            return crate::util::ERROR_OUT_OF_MEMORY;
        }
        return SUCCESS;
    }

    let code = begin_update(view, Some(&exec_dir[..]), Some(argv), flags | OPEN_WITH_STDERR);
    if code == SUCCESS && stage_line_type != LINE_STAT_UNTRACKED {
        return diff_init_highlight(view, &mut state.diff);
    }

    code
}

/// `stage_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn stage_read(mut view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    let state = view.private::<StageState>();

    if stage_line_type() == LineType(0) {
        return true;
    }

    if stage_line_type() == LINE_STAT_UNTRACKED {
        let mut line = None;
        let ok = pager_common_read(view, buf.as_deref().map(cstr), LINE_DEFAULT, Some(&mut line));

        if let (Some(line), true) = (line, shows_file_line_numbers(view)) {
            set_file_lineno(view, line, view.line[line].lineno());
        }
        return ok;
    }

    let Some(buf) = buf else {
        if !diff_done_highlight(view, &mut state.diff) {
            if !force_stop {
                report!("Failed to run the diff-highlight program: %s", opt().diff_highlight);
            }
            return false;
        }

        /* After git apply, git diff-files can sometimes return an empty line. */
        if view.lines() <= 1 && !force_stop {
            if let Some(prev) = view.prev {
                watch_apply(&mut view.watch, WATCH_INDEX);
                *STAGE_LINE_TYPE.get() = LineType(0);
                maximize_view(prev, false);
                return false;
            }
        }

        diff_restore_line(view, &mut state.diff);

        return true;
    };

    diff_common_read(view, buf, &mut state.diff)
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
