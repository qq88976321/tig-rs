// Written for tig-rs by qq88976321, 2026-12-27.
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

//! The diff view with the old lines on the left and the new lines on the right
//! (`diff-layout = side-by-side`).
//!
//! Each view line is a row of both columns, so that moving, scrolling and searching need not
//! know about them.  Its box is that of the new line and has the type of an added line; only
//! a row without a new line has the box and the type of the removed line.  Whatever looks at
//! the new version of the file therefore finds the same as in a unified diff.  The box of an
//! old line that is shown next to a new one is only known to [`RowSides`].

use crate::curses;
use crate::diff::{diff_hidden_indicator, diff_highlight_cells, diff_line_type, diff_view, uses_external_highlighter, DiffState};
use crate::draw::{draw_box_cells, draw_column_separator, draw_lineno, draw_space, draw_text, lineno_column_width, view_column_draw, view_max_len};
use crate::highlight::HighlightedLine;
use crate::line::{LineType, LINE_DEFAULT, LINE_DELIMITER};
use crate::options::opt;
use crate::search::grep_text;
use crate::types::{DiffLayout, ViewColumnType};
use crate::view::*;
use crate::wrap::{add_wrapped_row, has_continuation_marker};
use std::ops::Range;

/// The narrowest view that is divided into two columns.
const MIN_VIEW_WIDTH: i32 = 100;

/// Width of the line between the columns and the space behind it.
const SEPARATOR_WIDTH: i32 = 2;

/// What a view line shows in the two columns, apart from its own box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowSides {
    /// The line is not divided.
    #[default]
    FullWidth,
    /// The same text on both sides.
    Unchanged { old_lineno: u32 },
    /// The box `old` on the left side.
    Changed { old: u32 },
    OnlyOld,
    OnlyNew,
}

/// Whether a diff view of `width` columns is to be loaded side by side.
pub fn uses_side_by_side(width: i32) -> bool {
    opt().diff_layout == DiffLayout::SIDE_BY_SIDE && width >= MIN_VIEW_WIDTH && !opt().word_diff && !uses_external_highlighter()
}

/// Whether `view` shows a diff that has to be loaded again to be shown with `width` columns.
pub fn needs_other_layout(view: V, width: i32) -> bool {
    view == diff_view() && uses_side_by_side(width) != view.side_by_side
}

/// Whether `data` is a line of a file, or a note about it, if it is in a chunk.
pub fn is_chunk_line(data: &[u8]) -> bool {
    matches!(data.first(), Some(b' ' | b'+' | b'-' | b'\\'))
}

/// The number of the old line that `line` shows, or 0.
pub fn old_lineno(view: V, line: &Line) -> u32 {
    match view.boxes.row_sides(line.data) {
        RowSides::Unchanged { old_lineno } => old_lineno,
        RowSides::Changed { old } => view.boxes.file_lineno(old),
        RowSides::OnlyOld => view.boxes.file_lineno(line.data),
        RowSides::OnlyNew | RowSides::FullWidth => 0,
    }
}

/// A line of the diff that is stored in the view but not shown yet.
struct StoredLine {
    id: u32,
    type_: LineType,
}

fn store_line(mut view: V, data: &[u8], highlight: Option<Range<usize>>, lineno: u32, state: &mut DiffState) -> Option<StoredLine> {
    let type_ = diff_line_type(data, state);
    let hidden = diff_hidden_indicator(data, state);
    let text = &data[hidden..];
    let id = match (state.syntax.line_cells(data, hidden, type_, highlight.clone()), highlight) {
        (Some(cells), _) => view.boxes.add_cells(text, cells)?,
        (None, Some(Range { start, end })) => {
            let highlight = start.saturating_sub(hidden)..end.saturating_sub(hidden);

            view.boxes.add_cells(text, &diff_highlight_cells(text, type_, highlight))?
        }
        (None, None) => view.boxes.add(text, type_)?,
    };

    view.boxes.set_file_lineno(id, lineno);
    fit_line_number_column(view, lineno);
    Some(StoredLine { id, type_ })
}

fn add_row(mut view: V, line: StoredLine, sides: RowSides) -> bool {
    view.boxes.set_row_sides(line.id, sides);
    if opt().wrap_lines {
        return add_wrapped_row(view, Line::new(line.type_, line.id));
    }
    add_line_at(view, view.lines(), line.id, line.type_, false).is_some()
}

/// Add a line of a chunk that neither replaces another one nor is replaced.
pub fn add_unpaired_line(view: V, data: &[u8], state: &mut DiffState) -> bool {
    let (lineno, sides) = match data.first() {
        Some(b'+') => (state.chunk_lines.next_new(), RowSides::OnlyNew),
        Some(b'-') => (state.chunk_lines.next_old(), RowSides::OnlyOld),
        /* "\ No newline at end of file" is about the line before. */
        Some(b'\\') => match view.line.last().map(|line| view.boxes.row_sides(line.data)) {
            Some(sides @ (RowSides::OnlyNew | RowSides::OnlyOld)) => (0, sides),
            _ => (0, RowSides::Unchanged { old_lineno: 0 }),
        },
        _ => {
            let old_lineno = state.chunk_lines.next_old();

            fit_line_number_column(view, old_lineno);
            (state.chunk_lines.next_new(), RowSides::Unchanged { old_lineno })
        }
    };

    store_line(view, data, None, lineno, state).is_some_and(|line| add_row(view, line, sides))
}

/// Add removed lines and the added lines that replace them, the first next to the first and
/// so on.
pub fn add_changed_lines(view: V, mut lines: Vec<HighlightedLine>, state: &mut DiffState) -> bool {
    let removed = lines.iter().position(|(line, _)| line.first() == Some(&b'+')).unwrap_or(lines.len());
    let mut new_lines = lines.split_off(removed).into_iter();
    let mut old_lines = lines.into_iter();

    loop {
        let (old, new) = (old_lines.next(), new_lines.next());
        let is_pair = old.is_some() && new.is_some();
        let mut store = |(data, highlight): HighlightedLine| {
            let lineno = match data.first() {
                Some(b'+') => state.chunk_lines.next_new(),
                Some(b'-') => state.chunk_lines.next_old(),
                _ => 0,
            };

            store_line(view, &data, highlight, lineno, state)
        };

        let (old, new) = (old.map(&mut store), new.map(&mut store));
        let added = match (old.flatten(), new.flatten()) {
            (Some(old), Some(new)) => add_row(view, new, RowSides::Changed { old: old.id }),
            (Some(old), None) if !is_pair => add_row(view, old, RowSides::OnlyOld),
            (None, Some(new)) if !is_pair => add_row(view, new, RowSides::OnlyNew),
            (None, None) => return old_lines.len() == 0 && new_lines.len() == 0,
            _ => false,
        };

        if !added {
            return false;
        }
    }
}

/// The widths of the left and the right column of a view.
fn column_widths(view_width: i32) -> (i32, i32) {
    let left = ((view_width - SEPARATOR_WIDTH) / 2).max(0);

    (left, (view_width - SEPARATOR_WIDTH - left).max(0))
}

/// The width that horizontal scrolling is relative to: that of the narrower column, so that no
/// text is skipped.
pub fn scrolled_width(view: V) -> i32 {
    if !view.side_by_side {
        return view.width;
    }
    let line_numbers: i32 = foreach_view_column(view.columns)
        .filter(|column| column.type_ == ViewColumnType::LINE_NUMBER && column.opt.line_number.display && !column.hidden)
        .map(|column| lineno_column_width(column))
        .sum();

    (column_widths(view.width).0 - line_numbers).max(1)
}

/// Run `draw` with a view that is `width` columns wide, starts at the cursor and is scrolled
/// `scroll` columns to the right.
fn draw_in_column(mut view: V, width: i32, scroll: usize, draw: impl FnOnce()) {
    let (view_width, view_scroll) = (view.width, view.pos.col);

    view.width = width;
    view.pos.col = scroll;
    view.col = 0;
    draw();
    view.width = view_width;
    view.pos.col = view_scroll;
}

/// Draw one side of a row: the box and the line number `line`, or nothing.  Only the text is
/// scrolled.
fn draw_side(view: V, line: Option<(u32, u32)>, width: i32) {
    let is_continuation = view.line[view.curline].wrapped() && has_continuation_marker(view);
    let start = curses::getyx(view.win).1;
    let used = || curses::getyx(view.win).1 - start;

    draw_in_column(view, width, 0, || {
        for column in foreach_view_column(view.columns) {
            if column.type_ == ViewColumnType::LINE_NUMBER && !column.hidden {
                draw_lineno(view, column, line.map_or(0, |(_, lineno)| lineno));
            }
        }
    });

    let Some((id, _)) = line else {
        return;
    };
    let box_ = view.get().boxes.get(id);
    let has_marker = is_continuation && !box_.text.is_empty();
    if used() < width {
        draw_in_column(view, width - used(), view.pos.col, || {
            if view_max_len(view) > 0 && !(has_marker && draw_text(view, LINE_DELIMITER, b"+")) {
                draw_box_cells(view, &box_, 0);
            }
        });
    }
}

/// `diff_ops.draw`
pub fn draw(view: V, line: usize, lineno: u32) -> bool {
    let id = view.line[line].data;
    let sides = view.boxes.row_sides(id);
    let numbered = |id: u32| (id, view.boxes.file_lineno(id));
    let (old, new) = match sides {
        RowSides::FullWidth => return view_column_draw(view, line, lineno),
        RowSides::Unchanged { old_lineno } => (Some((id, old_lineno)), Some(numbered(id))),
        RowSides::Changed { old } => (Some(numbered(old)), Some(numbered(id))),
        RowSides::OnlyOld => (Some(numbered(id)), None),
        RowSides::OnlyNew => (None, Some(numbered(id))),
    };
    let (left, right) = column_widths(view.width);

    draw_side(view, old, left);
    let rest = left - curses::getyx(view.win).1;
    let fill_type = if old.is_some() { view.curtype } else { LINE_DEFAULT };

    draw_in_column(view, view.width, 0, || {
        if rest > 0 {
            draw_space(view, fill_type, rest, rest);
        }
        draw_column_separator(view);
    });
    draw_side(view, new, right);
    true
}

/// `diff_ops.grep`
pub fn grep(view: V, line: usize) -> bool {
    view_column_grep(view, line)
        || match view.boxes.row_sides(view.line[line].data) {
            RowSides::Changed { old } => grep_text(view, &[view.get().boxes.text(old)]),
            _ => false,
        }
}
