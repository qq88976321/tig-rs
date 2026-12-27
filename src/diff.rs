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

//! diff.c / diff.h — the diff view and the helpers shared by diff-like views.

use crate::apps::app_diff_highlight_load;
use crate::argv::{argv_size, DIFF_ARGS};
use crate::display::{foreach_displayed_view, open_editor, open_external_viewer, report_clear, view_is_displayed};
use crate::draw::redraw_view;
use crate::highlight::{self, ChangedLines};
use crate::io::{encoding_arg, io_done, io_error, io_exec, io_get, io_kill, io_run, io_run_buf, io_run_load, Io, IO_RD, IO_RP};
use crate::keys::get_view_key;
use crate::line::*;
use crate::options::{diff_context_arg, ignore_space_arg, opt, show_notes_arg, use_mailmap_arg, word_diff_arg};
use crate::pager::{pager_common_read, pager_request, pager_select};
use crate::parse::{chunk_header_marker_length, parse_blame_header, parse_blame_info, parse_chunk_header, parse_chunk_lineno, BlameCommit, BlameHeader, ChunkHeader};
use crate::refdb::{load_refs, ref_list_contains_tag};
use crate::watch::watch_dirty;
use crate::repo::repo;
use crate::request::*;
use crate::side_by_side::{self, uses_side_by_side, RowSides};
use crate::syntax::SyntaxHighlighter;
use crate::string::{cstr, strcmp, string_concat_path, string_copy_rev, string_copy_rev_from_commit_line, string_ncopy, string_trim, strstr, to_cstring, BString, Rev};
use crate::tig::{SIZEOF_REF, SIZEOF_REV, SIZEOF_STR};
use crate::types::ViewColumnType;
use crate::util::{get_status_message, Global, StatusCode, SUCCESS};
use crate::view::*;
use crate::wrap::{add_wrapped_line, wrapped_line_start};
use std::ops::Range;

/// The numbers of the lines that the current chunk still has to come, in both files.
#[derive(Debug, Default)]
pub struct ChunkLines {
    old: Range<u64>,
    new: Range<u64>,
}

impl ChunkLines {
    fn new(header: &ChunkHeader) -> ChunkLines {
        let range = |position: u64, lines: u64| position..position.saturating_add(lines);

        ChunkLines { old: range(header.old.position, header.old.lines), new: range(header.new.position, header.new.lines) }
    }

    pub fn next_old(&mut self) -> u32 {
        self.old.next().unwrap_or(0) as u32
    }

    pub fn next_new(&mut self) -> u32 {
        self.new.next().unwrap_or(0) as u32
    }

    /// The number of the next line, which is `line`: that in the old file for a removed
    /// line, else that in the new file.
    fn next_number(&mut self, line: &Line, combined_diff: bool) -> Option<u64> {
        let old = if diff_line_has_old(line) { self.old.next() } else { None };
        let new = if diff_line_has_new(line) { self.new.next() } else { None };

        /* Lines removed by a merge can come from any of its parents. */
        if combined_diff { new } else { new.or(old) }
    }
}

/// `struct diff_state`: private state of the diff and pager views; embedded in
/// `StageState`.
#[derive(Debug, Default)]
pub struct DiffState {
    pub after_commit_title: bool,
    pub after_diff: bool,
    pub reading_diff_chunk: bool,
    pub reading_diff_stat: bool,
    pub combined_diff: bool,
    pub adding_describe_ref: bool,
    /// Whether the diff is read from an external highlighter.
    pub highlight: bool,
    /// Changed lines that are held back for the built-in highlighter or to show them side by
    /// side.
    pub changed_lines: Option<ChangedLines>,
    /// Whether the built-in highlighter is used.
    pub highlight_changes: bool,
    pub syntax: SyntaxHighlighter,
    pub stage: bool,
    pub parents: u32,
    pub chunk_lines: ChunkLines,
    pub file: Option<BString>,
    pub lineno: u32,
    pub pos: Position,
    pub view_io: Io,
}

/// `diff_ops.open`: Open and read in all view content.
fn diff_open(mut view: V, flags: OpenFlags) -> StatusCode {
    let diff_argv = argv![
        "git", "show", encoding_arg(), "--pretty=fuller", "--root",
        "--patch-with-stat", use_mailmap_arg(),
        show_notes_arg(), diff_context_arg(), ignore_space_arg(),
        DIFF_ARGS, "%(cmdlineargs)", "--no-color", word_diff_arg(),
        "%(commit)", "--", "%(fileargs)"
    ];

    diff_save_line(view, view.private::<DiffState>(), flags);

    let is_reused = view_no_refresh(view, flags);
    let side_by_side = if is_reused { view.side_by_side } else { uses_side_by_side(opened_view_width(view, flags)) };
    let code = begin_update(view, None, Some(&diff_argv[..]), flags | OPEN_WITH_STDERR);
    if code != SUCCESS {
        return code;
    }
    view.side_by_side = side_by_side;
    if !is_reused {
        let enabled = opt().syntax_highlight && has_syntax_colors() && !opt().word_diff && !uses_external_highlighter();

        view.private::<DiffState>().syntax = SyntaxHighlighter::new(enabled);
    }

    diff_init_highlight(view, view.private::<DiffState>())
}

/// Whether an external program highlights the changed parts of lines.
pub fn uses_external_highlighter() -> bool {
    opt().diff_highlight.is_some_and(|program| !cstr(program).is_empty() && program != highlight::BUILTIN)
}

pub fn diff_init_highlight(mut view: V, state: &mut DiffState) -> StatusCode {
    state.changed_lines = view.side_by_side.then(ChangedLines::default);
    state.highlight_changes = false;

    let diff_highlight = match opt().diff_highlight {
        Some(diff_highlight) if !cstr(diff_highlight).is_empty() => diff_highlight,
        _ => return SUCCESS,
    };
    if opt().word_diff {
        return SUCCESS;
    }

    if diff_highlight == highlight::BUILTIN {
        state.changed_lines = Some(ChangedLines::default());
        state.highlight_changes = true;
        return SUCCESS;
    }

    let app = app_diff_highlight_load(diff_highlight);
    let mut io = Io::new();

    /* XXX This empty string keeps valgrind happy while preserving earlier
     * behavior of test diff/diff-highlight-test:diff-highlight-misconfigured.
     * Simpler would be to return error when user misconfigured, though we
     * don't want tig to fail when diff-highlight isn't present.  io_exec
     * below does not return error when app->argv[0] is empty or null as the
     * conditional might suggest. */
    let empty_argv: [&[u8]; 1] = [b""];
    let pipe = view.io.pipe;
    let ok = if app.argv.is_empty() {
        io_exec(&mut io, IO_RP, view.dir.as_deref(), &app.env, &empty_argv, pipe)
    } else {
        io_exec(&mut io, IO_RP, view.dir.as_deref(), &app.env, &app.argv[..], pipe)
    };
    if !ok {
        return error!("Failed to run %s", diff_highlight);
    }

    state.view_io = std::mem::replace(&mut view.io, io);
    state.highlight = true;

    SUCCESS
}

/// Finish highlighting at the end of the diff: show the lines that are still held back or
/// check that the external program worked.
pub fn diff_done_highlight(view: V, state: &mut DiffState) -> bool {
    if !diff_add_changed_lines(view, state) {
        return false;
    }
    if !state.highlight {
        return true;
    }
    io_kill(&mut state.view_io);
    io_done(&mut state.view_io)
}

/// C `ARRAY_SIZE(context->cell)`.
const DIFF_STAT_CELLS: usize = 8192;

/// Scratch storage for `struct diff_stat_context` (C keeps the 64 KiB cell array on the
/// stack and `strndup()`s every highlighted text piece; here both are reused buffers).
static DIFF_STAT_CELL: Global<Vec<BoxCell>> = Global::new(Vec::new());
static DIFF_STAT_CELL_TEXT: Global<Vec<u8>> = Global::new(Vec::new());

/// `struct diff_stat_context`.
struct DiffStatContext<'a> {
    /// C `context->text`: the text not yet covered by a cell.
    text: &'a [u8],
    type_: LineType,
    skip: bool,
    /// C `cell[]` + `cells`.
    cell: &'static mut Vec<BoxCell>,
    /// C `cell_text`, already joined (`argv_to_string_alloc(cell_text, "")`).
    cell_text: &'static mut Vec<u8>,
    /// C `cell_text != NULL` (which is also "`argv_size(cell_text) > 0`").
    has_cell_text: bool,
}

impl<'a> DiffStatContext<'a> {
    fn new(text: &'a [u8], type_: LineType, skip: bool) -> DiffStatContext<'a> {
        let cell = DIFF_STAT_CELL.get();
        let cell_text = DIFF_STAT_CELL_TEXT.get();

        cell.clear();
        cell_text.clear();
        DiffStatContext { text, type_, skip, cell, cell_text, has_cell_text: false }
    }
}

fn diff_common_add_cell(context: &mut DiffStatContext, length: usize, allow_empty: bool) -> bool {
    if !allow_empty && length == 0 {
        return true;
    }
    if context.cell.len() > DIFF_STAT_CELLS - 1 {
        report!("Too many diff cells, truncating");
        return false;
    }
    /* argv_appendn(&context->cell_text, context->text, length): an empty string is only
     * stored as the first element. */
    if context.skip && !(context.text.is_empty() && context.has_cell_text) {
        context.cell_text.extend_from_slice(&context.text[..length]);
        context.has_cell_text = true;
    }
    context.cell.push(BoxCell::new(context.type_, length));
    true
}

fn diff_common_add_line(mut view: V, text: &[u8], type_: LineType, context: &mut DiffStatContext) -> Option<usize> {
    let line_text: &[u8] = if context.has_cell_text { &context.cell_text[..] } else { text };
    let line = add_line_text_at(view, view.lines(), line_text, type_, context.cell.len())?;
    let id = view.line[line].data;

    if !view.boxes.set_cells(id, &context.cell[..]) {
        return None;
    }
    Some(line)
}

fn diff_common_add_cell_until(context: &mut DiffStatContext, s: &[u8], next_type: LineType) -> bool {
    let Some(sep) = strstr(context.text, s) else {
        return false;
    };

    if !diff_common_add_cell(context, sep, false) {
        return false;
    }

    context.text = &context.text[sep + if context.skip { s.len() } else { 0 }..];
    context.type_ = next_type;

    true
}

fn diff_common_read_diff_stat_part(context: &mut DiffStatContext, c: u8, next_type: LineType) -> bool {
    let sep = if c == b'|' {
        context.text.iter().rposition(|&b| b == c)
    } else {
        context.text.iter().position(|&b| b == c)
    };
    let Some(sep) = sep else {
        return false;
    };

    diff_common_add_cell(context, sep, false);
    context.text = &context.text[sep..];
    context.type_ = next_type;

    true
}

/// The cell computing part of C `diff_common_read_diff_stat()`.
fn diff_common_read_diff_stat_cells(context: &mut DiffStatContext) {
    diff_common_read_diff_stat_part(context, b'|', LINE_DEFAULT);
    if diff_common_read_diff_stat_part(context, b'B', LINE_DEFAULT) {
        /* Handle binary diffstat: Bin <deleted> -> <added> bytes */
        diff_common_read_diff_stat_part(context, b' ', LINE_DIFF_DEL);
        diff_common_read_diff_stat_part(context, b'-', LINE_DEFAULT);
        diff_common_read_diff_stat_part(context, b' ', LINE_DIFF_ADD);
        diff_common_read_diff_stat_part(context, b'b', LINE_DEFAULT);
    } else {
        diff_common_read_diff_stat_part(context, b'+', LINE_DIFF_ADD);
        diff_common_read_diff_stat_part(context, b'-', LINE_DIFF_DEL);
    }
    let rest = context.text.len();
    diff_common_add_cell(context, rest, false);
}

fn diff_common_read_diff_stat(view: V, text: &[u8]) -> Option<usize> {
    let mut context = DiffStatContext::new(text, LINE_DIFF_STAT, false);

    diff_common_read_diff_stat_cells(&mut context);

    diff_common_add_line(view, text, LINE_DIFF_STAT, &mut context)
}

/// The detection part of C `diff_common_add_diff_stat()`: is `text` (a C string), ignoring
/// its first `offset` bytes, a diff stat line.
fn diff_common_is_diff_stat(text: &[u8], offset: usize) -> bool {
    let start = text.get(offset..).unwrap_or(b"");
    let data = &start[start.iter().take_while(|&&c| c == b' ').count()..];
    let len = data.len();

    /* Ensure that '|' is present and the file name part contains
     * non-space characters. */
    let pipe = match data.iter().position(|&c| c == b'|') {
        Some(pipe) if pipe != 0 => &data[pipe..],
        _ => return false,
    };

    /* Detect remaining part of a diff stat line:
     *
     *	added                    |   40 +++++++++++
     *	remove                   |  124 --------------------------
     *	updated                  |   14 +----
     *	rename.from => rename.to |    0
     *	.../truncated file name  |   11 ++---
     *	binary add               |  Bin 0 -> 1234 bytes
     *	binary update            |  Bin 1234 -> 2345 bytes
     *	binary copy              |  Bin
     *	unmerged                 | Unmerged
     */
    let last = data[len - 1];

    (last == b'-' || last == b'+')
        || strstr(pipe, b" 0").is_some()
        || strstr(pipe, b"Bin").is_some()
        || strstr(pipe, b"Unmerged").is_some()
        || (last == b'0' && (strstr(data, b"=>").is_some() || data.starts_with(b"...")))
}

/// C `diff_common_add_diff_stat(view, text, offset)` -> line index.
pub fn diff_common_add_diff_stat(view: V, text: &[u8], offset: usize) -> Option<usize> {
    let text = cstr(text);

    if diff_common_is_diff_stat(text, offset) {
        return diff_common_read_diff_stat(view, text);
    }
    None
}

fn diff_common_read_diff_wdiff_group(context: &mut DiffStatContext) -> bool {
    let sep_add = strstr(context.text, b"{+");
    let sep_del = strstr(context.text, b"[-");
    let sep;
    let next_type;
    let end_delimiter: &[u8];

    match (sep_add, sep_del) {
        (None, None) => return false,
        (Some(add), None) => {
            sep = add;
            next_type = LINE_DIFF_ADD;
            end_delimiter = b"+}";
        }
        (Some(add), Some(del)) if add < del => {
            sep = add;
            next_type = LINE_DIFF_ADD;
            end_delimiter = b"+}";
        }
        (_, Some(del)) => {
            sep = del;
            next_type = LINE_DIFF_DEL;
            end_delimiter = b"-]";
        }
    }

    diff_common_add_cell(context, sep, false);

    context.type_ = next_type;
    context.text = &context.text[sep..];

    // workaround for a single }/] change
    let end_sep = strstr(&context.text[2..], end_delimiter).map(|pos| pos + 2);

    let len = match end_sep {
        // diff is not terminated
        None => context.text.len(),
        // separators are included in the add/del highlight
        Some(end_sep) => end_sep + 2,
    };

    diff_common_add_cell(context, len, false);

    context.text = &context.text[len..];
    context.type_ = LINE_DEFAULT;

    true
}

/// The cell computing part of C `diff_common_read_diff_wdiff()`.
fn diff_common_read_diff_wdiff_cells(context: &mut DiffStatContext) {
    /* Detect remaining part of a word diff line:
     *
     *	added {+new +} text
     *	removed[- something -] from the file
     *	replaced [-some-]{+same+} text
     *	there could be [-one-] diff part{+s+} in the {+any +} line
     */
    while diff_common_read_diff_wdiff_group(context) {}

    let rest = context.text.len();
    diff_common_add_cell(context, rest, true);
}

#[inline(never)]
fn diff_common_read_diff_wdiff(view: V, text: &[u8]) -> bool {
    let mut context = DiffStatContext::new(text, LINE_DEFAULT, false);

    diff_common_read_diff_wdiff_cells(&mut context);
    if opt().wrap_lines {
        return add_wrapped_line(view, text, LINE_DEFAULT, Some(&context.cell[..])).is_some();
    }
    diff_common_add_line(view, text, LINE_DEFAULT, &mut context).is_some()
}

/// The cell and text computing part of C `diff_common_highlight()`.
fn diff_common_highlight_cells(context: &mut DiffStatContext, type_: LineType) {
    let hi_type = if type_ == LINE_DIFF_ADD { LINE_DIFF_ADD_HIGHLIGHT } else { LINE_DIFF_DEL_HIGHLIGHT };
    let codes: [&[u8]; 2] = [b"\x1b[7m", b"\x1b[27m"];
    let types = [hi_type, type_];
    let mut i = 0;

    while diff_common_add_cell_until(context, codes[i], types[i]) {
        i = (i + 1) % 2;
    }

    let rest = context.text.len();
    diff_common_add_cell(context, rest, true);
}

fn diff_common_highlight(view: V, text: &[u8], type_: LineType) -> bool {
    let mut context = DiffStatContext::new(text, type_, true);

    diff_common_highlight_cells(&mut context, type_);
    if opt().wrap_lines {
        return add_wrapped_line(view, &context.cell_text[..], type_, Some(&context.cell[..])).is_some();
    }
    diff_common_add_line(view, text, type_, &mut context).is_some()
}

pub fn diff_highlight_cells(text: &[u8], type_: LineType, highlight: Range<usize>) -> [BoxCell; 3] {
    let highlight_type = if type_ == LINE_DIFF_ADD { LINE_DIFF_ADD_HIGHLIGHT } else { LINE_DIFF_DEL_HIGHLIGHT };

    [
        BoxCell::new(type_, highlight.start),
        BoxCell::new(highlight_type, highlight.len()),
        BoxCell::new(type_, text.len() - highlight.end),
    ]
}

/// Add a line of type `type_` with the bytes `highlight` marked as changed.
fn diff_add_highlighted_line(view: V, text: &[u8], type_: LineType, highlight: Range<usize>) -> bool {
    diff_add_line_cells(view, text, type_, &diff_highlight_cells(text, type_, highlight))
}

fn diff_add_line_cells(view: V, text: &[u8], type_: LineType, cells: &[BoxCell]) -> bool {
    if opt().wrap_lines {
        return add_wrapped_line(view, text, type_, Some(cells)).is_some();
    }
    add_line_text_at(view, view.lines(), text, type_, cells.len()).is_some_and(|line| view.get().boxes.set_cells(view.line[line].data, cells))
}

/// Add the lines that were held back.
fn diff_add_changed_lines(view: V, state: &mut DiffState) -> bool {
    let mut lines = state.changed_lines.as_mut().map(ChangedLines::take).unwrap_or_default();

    if !state.highlight_changes {
        lines.iter_mut().for_each(|(_, highlight)| *highlight = None);
    }
    if view.side_by_side && !state.combined_diff {
        return side_by_side::add_changed_lines(view, lines, state);
    }

    lines.into_iter().all(|(line, highlight)| diff_read_line(view, &line, highlight, state))
}

/// C `diff_common_read(view, data, state)`; `data` is the line (C string).
pub fn diff_common_read(view: V, data: &[u8], state: &mut DiffState) -> bool {
    let data = cstr(data);
    let reading_diff_chunk = state.reading_diff_chunk;
    let mut collect = |state: &mut DiffState| {
        reading_diff_chunk && state.changed_lines.as_mut().is_some_and(|changed_lines| changed_lines.collect(data))
    };

    collect(state) || (diff_add_changed_lines(view, state) && (collect(state) || diff_read_line(view, data, None, state)))
}

/// Whether the line number column shows the line numbers of the files.  Lines of a word diff
/// do not tell which file they are from.
pub fn shows_file_line_numbers(view: V) -> bool {
    view.side_by_side || (opt().diff_file_line_number && !opt().word_diff && view_has_flags(view, VIEW_DIFF_LIKE))
}

pub fn set_file_lineno(mut view: V, line: usize, lineno: u32) {
    let id = view.line[line].data;

    view.boxes.set_file_lineno(id, lineno);
    view_column_info_update(view, line);
}

/// The lines of the diff of the file that `line` is in, or of the next file if it is in none.
fn diff_file_lines(view: V, line: usize) -> Option<Range<usize>> {
    let has_header = view.line.iter().any(|line| line.type_ == LINE_DIFF_HEADER);

    if !has_header {
        /* The stage view shows the bare content of an untracked file. */
        return Some(0..view.lines());
    }

    let start = find_prev_line_in_commit_by_type(view, line, LINE_DIFF_HEADER)
        .or_else(|| find_next_line_by_type(view, line, LINE_DIFF_HEADER))?;
    let is_next_file = |line: &Line| line.type_ == LINE_DIFF_HEADER && !line.wrapped();
    let length = view.line[start + 1..].iter().position(is_next_file);

    Some(start..length.map_or(view.lines(), |length| start + 1 + length))
}

/// Go to line `lineno` of the new version of the file that the cursor is in, or to the
/// closest one that the diff shows.  A deleted file only has lines of the old version.
pub fn goto_file_line(view: V, lineno: u32) {
    let lines = diff_file_lines(view, view.pos.lineno).unwrap_or_default();
    let number = |line: usize| view.boxes.file_lineno(view.line[line].data);
    let closest = |in_new_version: bool| {
        lines
            .clone()
            .filter(|&line| number(line) != 0 && diff_line_has_new(&view.line[line]) == in_new_version)
            .min_by_key(|&line| number(line).abs_diff(lineno))
    };

    let Some(line) = closest(true).or_else(|| closest(false)) else {
        report!("The diff shows no lines of this file");
        return;
    };
    let found = number(line);

    select_view_line(view, line);
    if found == lineno {
        report_clear();
    } else {
        report!("Line %d is not part of the diff, the closest one is %d", lineno, found);
    }
}

/// Add one line of the diff, `highlight` being the part marked by the built-in highlighter.
fn diff_read_line(view: V, data: &[u8], highlight: Option<Range<usize>>, state: &mut DiffState) -> bool {
    let line = view.lines();

    if view.side_by_side && state.reading_diff_chunk && !state.combined_diff && side_by_side::is_chunk_line(data) {
        return side_by_side::add_unpaired_line(view, data, state);
    }
    if !diff_add_line(view, data, highlight, state) {
        return false;
    }
    if !shows_file_line_numbers(view) || !state.reading_diff_chunk || !view_has_line(view, line) {
        return true;
    }

    if view.line[line].type_ == LINE_DIFF_CHUNK {
        let mut header = ChunkHeader::default();

        state.chunk_lines = if parse_chunk_header(&mut header, data) { ChunkLines::new(&header) } else { ChunkLines::default() };
    } else if let Some(lineno) = state.chunk_lines.next_number(&view.line[line], state.combined_diff) {
        set_file_lineno(view, line, lineno as u32);
    }
    true
}

/// The type of a line, which depends on whether it is part of a chunk.
pub fn diff_line_type(data: &[u8], state: &DiffState) -> LineType {
    let mut type_ = get_line_type(data);

    /* ADD2 and DEL2 are only valid in combined diff hunks */
    if !state.combined_diff && (type_ == LINE_DIFF_ADD2 || type_ == LINE_DIFF_DEL2) {
        type_ = LINE_DEFAULT;
    }

    /* DEL_FILE, ADD_FILE and START are only valid outside diff chunks */
    if state.reading_diff_chunk {
        if type_ == LINE_DIFF_DEL_FILE || type_ == LINE_DIFF_START {
            type_ = LINE_DIFF_DEL;
        } else if type_ == LINE_DIFF_ADD_FILE {
            type_ = LINE_DIFF_ADD;
        }
    }

    type_
}

/// The length of the `+` and `-` signs that `diff-indicator` hides in front of a chunk line.
pub fn diff_hidden_indicator(data: &[u8], state: &DiffState) -> usize {
    if opt().diff_indicator || state.stage { 0 } else { (state.parents as usize).min(data.len()) }
}

fn diff_add_line(mut view: V, data: &[u8], highlight: Option<Range<usize>>, state: &mut DiffState) -> bool {
    let mut data = data;
    let mut hidden_indicator = 0;
    let type_ = diff_line_type(data, state);

    if view.lines() == 0 && type_ != LINE_COMMIT {
        state.reading_diff_stat = true;
    }

    /* combined diffs lack LINE_DIFF_START and we don't know
     * if this is a combined diff until we see a "@@@" */
    if !state.after_diff && data.first() == Some(&b' ') && data.get(1) != Some(&b' ') {
        state.reading_diff_stat = true;
    }

    if state.reading_diff_stat {
        if diff_common_add_diff_stat(view, data, 0).is_some() {
            return true;
        }
        state.reading_diff_stat = false;
    } else if type_ == LINE_DIFF_START {
        state.reading_diff_stat = true;
    }

    if !state.after_commit_title && data.starts_with(b"    ") {
        let mut line = None;

        if !pager_common_read(view, Some(data), LINE_DEFAULT, Some(&mut line)) {
            return false;
        }
        if let Some(line) = line {
            view.line[line].set_commit_title(true);
        }
        state.after_commit_title = true;
        return true;
    }

    if type_ == LINE_DIFF_HEADER {
        state.after_diff = true;
        state.reading_diff_chunk = false;
        state.syntax.start_file();
    } else if type_ == LINE_DIFF_DEL_FILE {
        state.syntax.set_old_path(data);
    } else if type_ == LINE_DIFF_ADD_FILE {
        state.syntax.set_new_path(data);
    } else if type_ == LINE_DIFF_CHUNK {
        let len = chunk_header_marker_length(data) as usize;
        let Some(context) = strstr(&data[len..], b"@@").map(|pos| pos + len) else {
            return false;
        };
        let Some(line) = add_line_text_at(view, view.lines(), data, LINE_DIFF_CHUNK, len) else {
            return false;
        };

        let id = view.line[line].data;
        let textlen = view.boxes.text(id).len();
        let first = (context + len).min(textlen);
        let cells = [BoxCell::new(LINE_DIFF_CHUNK, first), BoxCell::new(LINE_DIFF_STAT, textlen - first)];

        view.boxes.set_cells(id, &cells);
        state.combined_diff = len > 2;
        state.parents = (len as u32).wrapping_sub(1);
        state.reading_diff_chunk = true;
        state.syntax.start_chunk();
        return true;
    } else if type_ == LINE_COMMIT {
        state.reading_diff_chunk = false;
    }

    if opt().word_diff && state.reading_diff_chunk &&
       /* combined diff format is not using word diff */
       !state.combined_diff
    {
        return diff_common_read_diff_wdiff(view, data);
    }

    if state.reading_diff_chunk {
        hidden_indicator = diff_hidden_indicator(data, state);
        if !state.combined_diff {
            if let Some(cells) = state.syntax.line_cells(data, hidden_indicator, type_, highlight.clone()) {
                return diff_add_line_cells(view, &data[hidden_indicator..], type_, cells);
            }
        }
        data = &data[hidden_indicator..];
    }

    if let Some(Range { start, end }) = highlight {
        return diff_add_highlighted_line(view, data, type_, start.saturating_sub(hidden_indicator)..end.saturating_sub(hidden_indicator));
    }

    if state.highlight && data.contains(&0x1b) {
        return diff_common_highlight(view, data, type_);
    }

    pager_common_read(view, Some(data), type_, None)
}

/// The file name of a diff stat line (without graph prefix), the new name for a rename.
/// Names truncated by git are returned as they are (".../name").  False when `text` has
/// no name part.
pub fn diff_stat_get_pathname(text: &[u8], file: &mut Vec<u8>) -> bool {
    let name = match text.iter().rposition(|&c| c == b'|') {
        Some(pipe) => text[..pipe].trim_ascii(),
        None => return false,
    };

    file.clear();

    let Some(arrow) = strstr(name, b" => ") else {
        file.extend_from_slice(name);
        return !name.is_empty();
    };

    /* Renames: "old => new" or "common/{old => new}/common", either side of the braces
     * may be empty. */
    let open = name[..arrow].iter().rposition(|&c| c == b'{');
    let close = name[arrow..].iter().position(|&c| c == b'}').map(|pos| pos + arrow);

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
    !file.is_empty()
}

/// The file name in the header line of a combined diff; `None` for other headers.
fn diff_combined_header_pathname(text: &[u8]) -> Option<&[u8]> {
    text.strip_prefix(b"diff --cc ").or_else(|| text.strip_prefix(b"diff --combined "))
}

/// The diff stat of a merge commit lists the files changed relative to the first parent,
/// its combined diff only those changed relative to all parents, so the n-th stat line
/// does not belong to the n-th diff header.  Look the file up by name instead: `header`
/// is the first diff header after the stat line `stat`.
#[cold]
#[inline(never)]
fn diff_find_combined_header_from_stat(view: V, stat: usize, header: usize) -> Option<usize> {
    let mut file = Vec::new();

    if !diff_stat_get_pathname(box_text(view, stat), &mut file) {
        return None;
    }

    /* git shortens long names to ".../<end of the name>". */
    let (file, truncated) = match file.strip_prefix(b"...") {
        Some(end) if end.starts_with(b"/") => (end, true),
        _ => (&file[..], false),
    };
    let mut line = header;

    while view_has_line(view, line) && view.line[line].type_ != LINE_COMMIT {
        if view.line[line].type_ == LINE_DIFF_HEADER {
            if let Some(name) = diff_combined_header_pathname(box_text(view, line)) {
                if if truncated { name.ends_with(file) } else { name == file } {
                    return Some(line);
                }
            }
        }
        line += 1;
    }

    None
}

fn diff_find_stat_entry(view: V, line: usize, type_: LineType) -> bool {
    let marker = find_next_line_by_type(view, line, type_);

    match marker {
        Some(marker) => Some(line) == find_prev_line_by_type(view, marker, LINE_DIFF_HEADER),
        None => false,
    }
}

/// NB: like C this may return the index one past the last line (the header search ran
/// off the end of the view); such an index is not a line, callers get `None`/clamping from
/// the helpers they pass it to.
fn diff_find_header_from_stat(view: V, line: usize) -> Option<usize> {
    if view.line[line].type_ == LINE_DIFF_STAT {
        let mut file_number = 0;
        let stat = line;
        let mut line = line;

        if let Some(header) = find_line_by_type(view, stat, LINE_DIFF_HEADER, 1, LINE_COMMIT) {
            if diff_combined_header_pathname(box_text(view, header)).is_some() {
                return diff_find_combined_header_from_stat(view, stat, header);
            }
        }

        while view_has_line(view, line) && view.line[line].type_ == LINE_DIFF_STAT {
            file_number += 1;
            line = line.wrapping_sub(1);
        }

        line = 0;
        while view_has_line(view, line) {
            line = find_next_line_by_type(view, line, LINE_DIFF_HEADER)?;

            if diff_find_stat_entry(view, line, LINE_DIFF_INDEX)
                || diff_find_stat_entry(view, line, LINE_DIFF_OLDMODE)
                || diff_find_stat_entry(view, line, LINE_DIFF_SIMILARITY)
            {
                if file_number == 1 {
                    break;
                }
                file_number -= 1;
            }
            line += 1;
        }

        return Some(line);
    }

    None
}

/// Is the diff stat line `line` part of a merge commit.
#[cold]
#[inline(never)]
fn diff_stat_in_merge(view: V, line: usize) -> bool {
    find_line_by_type(view, line, LINE_PP_MERGE, -1, LINE_COMMIT).is_some()
}

pub fn diff_common_enter(view: V, request: Request, line: usize) -> Request {
    if view.line[line].type_ == LINE_DIFF_STAT {
        let Some(line) = diff_find_header_from_stat(view, line) else {
            if diff_stat_in_merge(view, line) {
                report!("The merge has no combined diff for this file");
            } else {
                report!("Failed to find file diff");
            }
            return REQ_NONE;
        };

        select_view_line(view, line);
        report_clear();
        REQ_NONE
    } else {
        pager_request(view, request, line)
    }
}

pub fn diff_save_line(view: V, state: &mut DiffState, flags: OpenFlags) {
    if flags.has(OPEN_RELOAD) {
        let line = view.pos.lineno;
        let file = if view_has_line(view, line) { diff_get_pathname(view, line, false) } else { None };

        if let Some(file) = file {
            /* C interns the name with get_path(); the state owns its copy here. */
            state.file = Some(file.to_vec());
            state.lineno = diff_get_lineno(view, line, false);
            state.pos = view.pos;
        }
    }
}

/*
 * Whether a line in a diff chunk is part of the old or the new file. In
 * combined diffs, the old file is the first parent: lines added or removed
 * relative to the second parent only (ADD2 and DEL2) are not marked in
 * the first column, ADD2 lines being in the first parent and DEL2 lines
 * not.
 */
#[inline]
fn diff_line_has_old(line: &Line) -> bool {
    line.type_ != LINE_DIFF_ADD && line.type_ != LINE_DIFF_DEL2 && line.type_ != LINE_DIFF_NO_NEWLINE
}

#[inline]
fn diff_line_has_new(line: &Line) -> bool {
    line.type_ != LINE_DIFF_DEL && line.type_ != LINE_DIFF_DEL2 && line.type_ != LINE_DIFF_NO_NEWLINE
}

pub fn diff_restore_line(view: V, state: &mut DiffState) {
    let Some(file) = state.file.take() else {
        return;
    };
    let mut line = Some(view.lines().wrapping_sub(1));

    while let Some(pos) = line {
        let Some(header) = find_prev_line_by_type(view, pos, LINE_DIFF_HEADER) else {
            line = None;
            break;
        };

        line = Some(header);
        if let Some(pathname) = diff_get_pathname(view, header, false) {
            if strcmp(pathname, &file) == 0 {
                break;
            }
        }
        line = Some(header.wrapping_sub(1));
    }

    let Some(mut line) = line else {
        return;
    };

    while let Some(chunk) = find_next_line_by_type(view, line, LINE_DIFF_CHUNK) {
        let mut lineno = diff_get_lineno(view, chunk, false);

        line = chunk + 1;
        while view_has_line(view, line) && view.line[line].type_ != LINE_DIFF_CHUNK {
            if lineno == state.lineno {
                let lineno = line;
                let offset = lineno.wrapping_sub(state.pos.lineno.wrapping_sub(state.pos.offset));

                goto_view_line(view, offset, lineno);
                redraw_view(view);
                return;
            }
            if diff_line_has_new(&view.line[line]) {
                lineno = lineno.wrapping_add(1);
            }
            line += 1;
            while view_has_line(view, line) && view.line[line].wrapped() {
                line += 1;
            }
        }
    }
}

fn diff_read_describe(view: V, buffer: Option<&[u8]>, state: &mut DiffState) -> bool {
    let line = find_next_line_by_type(view, 0, LINE_PP_REFS);

    if let (Some(line), Some(buffer)) = (line, buffer) {
        let ref_ = string_trim(buffer);
        let sep = if strcmp(b"Refs: ", box_text(view, line)) == 0 { "" } else { ", " };

        if !ref_.is_empty() && !append_line_format!(view, line, "%s%s", sep, ref_) {
            return false;
        }
    }

    true
}

/// `diff_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn diff_read(mut view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    let state = view.private::<DiffState>();

    if state.adding_describe_ref {
        return diff_read_describe(view, buf.as_deref(), state);
    }

    let Some(buf) = buf else {
        if !diff_done_highlight(view, state) {
            if !force_stop {
                report!("Failed to run the diff-highlight program: %s", opt().diff_highlight);
            }
            return false;
        }

        /* Fall back to retry if no diff will be shown. */
        if view.lines() == 0 && !opt().file_args.is_null() {
            let pos = argv_size(&view.argv) as isize - argv_size(&opt().file_args) as isize - 1;

            if pos > 0 && strcmp(&view.argv[pos as usize], b"--") == 0 {
                view.argv.vec().truncate(pos as usize);

                if view.pipe {
                    io_done(&mut view.io);
                }
                if view_exec(view, OPEN_DEFAULT) {
                    return false;
                }
            }
        }

        let env = view.env();
        if env.blame_lineno != 0 {
            state.file = Some(cstr(&env.file).to_vec());
            state.lineno = env.blame_lineno as u32;
            state.pos.offset = 0;
            state.pos.lineno = view.lines().wrapping_sub(1);

            env.blame_lineno = 0;
        }

        diff_restore_line(view, state);

        if !state.adding_describe_ref && !ref_list_contains_tag(&view.vid) {
            let vid = view.vid.clone();
            let describe = &view.env().describe;
            let code = if describe.is_empty() {
                let describe_argv = argv!["git", "describe", "--tags", &vid];

                begin_update(view, None, Some(&describe_argv[..]), OPEN_EXTRA)
            } else {
                let mut describe_argv: Vec<&[u8]> = vec![b"git", b"describe", b"--tags"];

                describe_argv.extend(describe.iter().map(|arg| &arg[..]));
                describe_argv.push(&vid);
                begin_update(view, None, Some(&describe_argv[..]), OPEN_EXTRA)
            };

            if code != SUCCESS {
                report!("Failed to load describe data: %s", get_status_message(code));
                return true;
            }

            state.adding_describe_ref = true;
            return false;
        }

        return true;
    };

    diff_common_read(view, buf, state)
}

fn diff_blame_line(ref_: &[u8], file: &[u8], lineno: u64, header: &mut BlameHeader, commit: &mut BlameCommit) -> bool {
    let mut author = BString::new();
    let mut committer = BString::new();
    let mut line_arg = BString::new();
    let mut io = Io::new();
    let mut ok = false;
    let mut header = Some(header);

    if !string_format!(line_arg, SIZEOF_STR, "-L%lu,+1", lineno) {
        return false;
    }

    let blame_argv = argv!["git", "blame", encoding_arg(), "-p", &line_arg, ref_, "--", file];

    if !io_run(&mut io, IO_RD, Some(&repo().exec_dir[..]), &[], &blame_argv) {
        return false;
    }

    while let Some(buf) = io_get(&mut io, b'\n', true) {
        let buf = cstr(buf);

        if let Some(blame_header) = header.take() {
            if !parse_blame_header(blame_header, buf) {
                break;
            }
        } else if parse_blame_info(commit, &mut author, &mut committer, buf) {
            ok = commit.filename.is_some();
            break;
        }
    }

    if io_error(&io) != 0 {
        ok = false;
    }

    io_done(&mut io);
    ok
}

pub fn diff_get_lineno(view: V, line: usize, old: bool) -> u32 {
    let mut chunk_header = ChunkHeader::default();

    /* Verify that we are after a diff header and one of its chunks */
    let header = find_prev_line_by_type(view, line, LINE_DIFF_HEADER);
    let chunk = find_prev_line_by_type(view, line, LINE_DIFF_CHUNK);
    let (Some(header), Some(chunk)) = (header, chunk) else {
        return 0;
    };
    if chunk < header {
        return 0;
    }

    /*
     * In a chunk header, the number after the '+' sign is the number of its
     * following line, in the new version of the file. We increment this
     * number for each non-deletion line, until the given line position.
     */
    if !parse_chunk_header(&mut chunk_header, box_text(view, chunk)) {
        return 0;
    }

    let mut lineno = if old { chunk_header.old.position } else { chunk_header.new.position } as u32;

    let line = wrapped_line_start(view, line);
    let has_old = |line: &Line| match view.boxes.row_sides(line.data) {
        RowSides::FullWidth => diff_line_has_old(line),
        _ => side_by_side::old_lineno(view, line) != 0,
    };

    for chunk in &view.line[chunk + 1..line.max(chunk + 1)] {
        if chunk.wrapped() {
            continue;
        }
        if if old { has_old(chunk) } else { diff_line_has_new(chunk) } {
            lineno = lineno.wrapping_add(1);
        }
    }

    lineno
}

#[cold]
#[inline(never)]
fn diff_trace_origin(view: V, request: Request, line: usize) -> Request {
    let commit_line = find_prev_line_by_type(view, line, LINE_COMMIT);
    let mut id = Rev::new();
    let diff = find_prev_line_by_type(view, line, LINE_DIFF_HEADER);
    let chunk = find_prev_line_by_type(view, line, LINE_DIFF_CHUNK);
    let chunk_marker = if view.line[line].type_ == LINE_DIFF_DEL { b'-' } else { b'+' };
    let mut lineno: u64 = 0;
    let mut ref_ = BString::new();
    let mut header = BlameHeader::default();
    let mut commit = BlameCommit::default();

    let (diff, chunk) = match (diff, chunk) {
        (Some(diff), Some(chunk)) if chunk != line && !commit_line.is_some_and(|commit_line| diff < commit_line) => (diff, chunk),
        _ => {
            report!("The line to trace must be inside a diff chunk");
            return REQ_NONE;
        }
    };

    let Some(file) = diff_get_pathname(view, line, view.line[line].type_ == LINE_DIFF_DEL) else {
        report!("Failed to read the file name");
        return REQ_NONE;
    };

    let chunk_data = box_text(view, chunk);

    if !parse_chunk_lineno(&mut lineno, chunk_data, chunk_marker as i32) {
        report!("Failed to read the line number");
        return REQ_NONE;
    }

    if lineno == 0 {
        report!("This is the origin of the line");
        return REQ_NONE;
    }

    /* C counts the lines here; this also knows about wrapped lines. */
    lineno = diff_get_lineno(view, line, chunk_marker == b'-') as u64;

    if let Some(commit_line) = commit_line {
        string_copy_rev_from_commit_line(&mut id, box_text(view, commit_line));
    } else {
        string_ncopy(&mut id, SIZEOF_REV, &view.vid);
    }

    if chunk_marker == b'-' {
        string_format!(ref_, SIZEOF_REF, "%s^", id);
    } else {
        string_ncopy(&mut ref_, SIZEOF_REF, &id);
    }

    if !diff_blame_line(&ref_, file, lineno, &mut header, &mut commit) {
        report!("Failed to read blame data");
        return REQ_NONE;
    }

    let env = view.env();
    string_ncopy(&mut env.file, SIZEOF_STR, commit.filename.unwrap_or(b""));
    string_copy_rev(if request == REQ_VIEW_BLAME { &mut env.ref_ } else { &mut env.commit }, &header.id);
    env.goto_lineno = (header.orig_lineno as u64).wrapping_sub(1);

    request
}

/// C `diff_get_pathname(view, line, old)`: `None` when no file name is found.  Detached
/// reference into the view's box text.
pub fn diff_get_pathname(view: V, line: usize, old: bool) -> Option<&'static [u8]> {
    let header = find_prev_line_in_commit_by_type(view, line, LINE_DIFF_HEADER)?;

    if !old {
        let prefixes: [&[u8]; 2] = [b"diff --cc ", b"diff --combined "];
        let text = box_text(view, header);

        for prefix in prefixes {
            if let Some(dst) = strstr(text, prefix) {
                return Some(&text[dst + prefix.len()..]);
            }
        }
    }

    let file = find_next_line_in_diff_by_type(view, header + 1, if old { LINE_DIFF_DEL_FILE } else { LINE_DIFF_ADD_FILE });
    if let Some(file) = file {
        let mut name = box_text(view, file);

        if name.starts_with(if old { b"--- " } else { b"+++ " }) {
            name = &name[4..];
        }

        if opt().diff_noprefix {
            return Some(name);
        }

        /* Handle mnemonic prefixes, such as "b/" and "w/". */
        if name.starts_with(b"a/") || name.starts_with(b"b/") || name.starts_with(b"i/") || name.starts_with(b"w/") {
            name = &name[2..];
        }
        return Some(name);
    }

    let file = find_next_line_in_diff_by_type(view, header + 1, if old { LINE_DIFF_RENAME_FROM } else { LINE_DIFF_RENAME_TO });
    if let Some(file) = file {
        let name = box_text(view, file);
        let skip = if old { "rename from ".len() } else { "rename to ".len() };

        return Some(name.get(skip..).unwrap_or(b""));
    }

    None
}

/// git history was added in git 2.54.
#[cold]
#[inline(never)]
fn git_has_history_command() -> bool {
    static CHECKED: Global<bool> = Global::new(false);
    static FOUND: Global<bool> = Global::new(false);

    if !*CHECKED.get() {
        let list_cmds_argv = argv!["git", "--list-cmds=main"];
        let mut io = Io::new();

        io_run_load(&mut io, &list_cmds_argv, b"\n", &mut |name, _value| {
            if strcmp(name, b"history") == 0 {
                *FOUND.get() = true;
            }
            SUCCESS
        });
        *CHECKED.get() = true;
    }

    *FOUND.get()
}

/// C `diff_common_reword(view, line)`: reword the commit whose header or message `line`
/// belongs to; false when `line` is not part of a commit header or message.
pub fn diff_common_reword(view: V, line: usize) -> bool {
    let commit_line = find_line_by_type(view, line, LINE_COMMIT, -1, LINE_DIFF_HEADER);
    let mut id = Rev::new();
    let mut name = BString::new();
    let mut rev = BString::new();

    let Some(commit_line) = commit_line else {
        return false;
    };
    if find_line_by_type(view, line, LINE_DIFF_STAT, -1, LINE_COMMIT).is_some() {
        return false;
    }

    reword_commit(view, commit_line, &mut id, &mut name, &mut rev)
}

#[cold]
#[inline(never)]
fn reword_commit(view: V, commit_line: usize, id: &mut Rev, name: &mut BString, rev: &mut BString) -> bool {
    if !git_has_history_command() {
        report!("Rewording commits requires git history (git 2.54 or newer)");
        return true;
    }

    string_copy_rev_from_commit_line(id, box_text(view, commit_line));

    /* Name the diff view's commit relative to a branch so that it can
     * be found after the rewrite. git history refuses merges, so the
     * name will point to the rewritten commit. */
    if view_is_displayed(diff_view()) && diff_view().prev.is_some() {
        let vid = diff_view().vid.clone();
        let name_rev_argv = argv!["git", "name-rev", "--name-only", "--no-undefined", "--refs=refs/heads/*", &vid];

        io_run_buf(&name_rev_argv, name, SIZEOF_REF, None, false);
    }

    let reword_argv = argv!["git", "history", "reword", &*id];
    if !open_external_viewer(&reword_argv, Some(&repo().cdup[..]), false, false, false, false, false, b"") {
        return true;
    }

    /* The descendants were rewritten too, so refresh all views and clear
     * their watches to avoid refreshing them twice. */
    load_refs(true);
    for (_, mut other) in foreach_displayed_view() {
        watch_dirty(&mut other.watch);

        if other == diff_view() {
            if !cstr(name).is_empty() && string_format!(*rev, SIZEOF_STR, "refs/heads/%s", &name[..]) {
                let rev_parse_argv = argv!["git", "rev-parse", "--verify", "--quiet", &*rev];

                io_run_buf(&rev_parse_argv, &mut other.env().commit, SIZEOF_REV, None, false);
            }
            reload_view(other);
        } else if view_can_refresh(other) {
            refresh_view(other);
        }
    }

    report!("Reworded commit %s", &*id);
    true
}

pub fn diff_common_edit(view: V, request: Request, line: usize) -> Request {
    let file: Option<BString>;
    let mut path = BString::new();
    let lineno: u32;

    if view.line[line].type_ == LINE_DIFF_STAT {
        file = Some(cstr(&view.env().file).to_vec());
        lineno = view.env().lineno as u32;
    } else {
        file = diff_get_pathname(view, line, false).map(|file| file.to_vec());
        lineno = diff_get_lineno(view, line, false);
    }

    let file = match file {
        Some(file) if !file.is_empty() => file,
        _ => {
            report!("Nothing to edit");
            return REQ_NONE;
        }
    };

    if !string_concat_path(&mut path, SIZEOF_STR, &repo().cdup, &file) || unsafe { libc::access(to_cstring(&path).as_ptr(), libc::R_OK) } != 0 {
        report!("Failed to open file: %s", file);
        return REQ_NONE;
    }

    open_editor(&file, lineno);
    REQ_NONE
}

/// `diff_ops.request`: Handle a request for the selected line.
fn diff_request(view: V, request: Request, line: usize) -> Request {
    match request {
        REQ_VIEW_BLAME | REQ_VIEW_BLOB => {
            if view.line[line].type_ == LINE_DIFF_STAT {
                let env = view.env();

                string_copy_rev(if request == REQ_VIEW_BLAME { &mut env.ref_ } else { &mut env.commit }, &view.vid);
                env.goto_lineno = 0;
                return request;
            }
            diff_trace_origin(view, request, line)
        }

        REQ_EDIT => {
            if diff_common_reword(view, line) {
                return REQ_NONE;
            }
            diff_common_edit(view, request, line)
        }

        REQ_ENTER => diff_common_enter(view, request, line),

        REQ_REFRESH => {
            reload_view(view);
            REQ_NONE
        }

        _ => pager_request(view, request, line),
    }
}

/// C `diff_common_select(view, line, changes_msg)`; `changes_msg` `None` is C `NULL`.
pub fn diff_common_select(mut view: V, line: usize, changes_msg: Option<&[u8]>) {
    let env = view.env();

    if view.line[line].type_ == LINE_DIFF_STAT {
        if let Some(header) = diff_find_header_from_stat(view, line) {
            if let Some(file) = diff_get_pathname(view, header, false) {
                match diff_get_pathname(view, header, true) {
                    Some(old_file) => string_ncopy(&mut env.file_old, SIZEOF_STR, old_file),
                    None => env.file_old.clear(),
                }
                string_ncopy(&mut env.file, SIZEOF_STR, file);
                env.lineno = 0;
                env.goto_lineno = 0;
                env.blob.clear();
            }
        } else if diff_stat_in_merge(view, line) {
            /* A file the merge has no combined diff for. */
            let mut file = Vec::new();

            if diff_stat_get_pathname(box_text(view, line), &mut file) && !file.starts_with(b".../") {
                env.file_old.clear();
                string_ncopy(&mut env.file, SIZEOF_STR, &file);
                env.lineno = 0;
                env.goto_lineno = 0;
                env.blob.clear();
            }
        }

        let key = get_view_key(view, REQ_ENTER);
        string_format!(view.ref_, SIZEOF_REF, "Press '%s' to jump to file diff", key);
    } else {
        if let Some(file) = diff_get_pathname(view, line, false) {
            match diff_get_pathname(view, line, true) {
                Some(old_file) => string_ncopy(&mut env.file_old, SIZEOF_STR, old_file),
                None => env.file_old.clear(),
            }
            if let Some(changes_msg) = changes_msg {
                string_format!(view.ref_, SIZEOF_REF, "%s to '%s'", changes_msg, file);
            }
            string_ncopy(&mut env.file, SIZEOF_STR, file);
            env.goto_lineno = diff_get_lineno(view, line, false) as u64;
            env.lineno = env.goto_lineno;
            if env.goto_lineno > 0 {
                env.goto_lineno -= 1;
            }
            env.lineno_old = diff_get_lineno(view, line, true) as u64;
            env.blob.clear();
        } else {
            env.goto_lineno = line as u64 + 1;
            env.lineno = env.goto_lineno;
            let id = view.ops.id.get();
            string_ncopy(&mut view.ref_, SIZEOF_REF, id);
        }
    }
    pager_select(view, line);
}

/// `diff_ops.select`: Select a line.
fn diff_select(view: V, line: usize) {
    diff_common_select(view, line, Some(b"Changes"));
}

/// `diff_ops`
pub static DIFF_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::Commit,
    flags: ViewFlag(VIEW_DIFF_LIKE.0 | VIEW_ADD_DESCRIBE_REF.0 | VIEW_ADD_PAGER_REFS.0 | VIEW_FILE_FILTER.0 | VIEW_REFRESH.0 | VIEW_FLEX_WIDTH.0),
    private_new: Some(new_private::<DiffState>),
    open: diff_open,
    read: Some(diff_read),
    draw: side_by_side::draw,
    request: diff_request,
    grep: side_by_side::grep,
    select: diff_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(crate::pager::pager_get_column_data),
};

/// `DEFINE_VIEW(diff)`: `struct view diff_view`.
pub static DIFF_VIEW: Global<View> = Global::new(View::new("diff", &DIFF_OPS));

/// `&diff_view`
#[inline]
pub fn diff_view() -> V {
    V::from_global(&DIFF_VIEW)
}

/// `open_diff_view(prev, flags)`
#[inline]
pub fn open_diff_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, diff_view(), flags);
}
