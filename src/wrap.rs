// Copyright (c) 2006-2026 Jonas Fonseca <jonas.fonseca@gmail.com>
// Modified: split off pager.rs and extended for tig-rs by qq88976321, 2026-12-25.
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

//! Splitting long text lines over several view lines (`wrap-lines`).
//!
//! All wrapped lines of a view are split for the same `View::wrap_width`.  The width
//! that is really available changes when the view is resized, when line numbers are toggled
//! and when the line number column gets another digit while loading; `rewrap_view()` then
//! splits the lines again without reading them again.

use crate::curses;
use crate::display::view_is_displayed;
use crate::draw::lineno_column_width;
use crate::line::LineType;
use crate::options::opt;
use crate::search::reset_search;
use crate::side_by_side::{scrolled_width, RowSides};
use crate::string::{utf8_length, utf8proc_iterate};
use crate::types::ViewColumnType;
use crate::view::*;
use std::ops::Range;

/// Width of the `+` drawn in front of continuation lines.
const CONTINUATION_MARKER_WIDTH: usize = 1;

/// The columns that wrapped lines are split for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrapWidth {
    first: usize,
    continuation: usize,
    /// The columns for the text on each side of a side-by-side diff; 0 in other views.
    side: usize,
}

impl WrapWidth {
    /// The width for the text on one side of a side-by-side diff.
    fn of_side(self) -> WrapWidth {
        let marker = self.first - self.continuation;

        WrapWidth { first: self.side, continuation: self.side.saturating_sub(marker), side: self.side }
    }
}

/// Whether continuation lines are drawn with a `+`.  They need none when every other line
/// has a line number.
pub fn has_continuation_marker(view: V) -> bool {
    !foreach_view_column(view.columns)
        .any(|column| column.type_ == ViewColumnType::LINE_NUMBER && column.opt.line_number.display && column.opt.line_number.interval == 1)
}

/// The columns of the view that are left for the text.
fn text_width(view: V) -> WrapWidth {
    let mut width = view.width;

    for column in foreach_view_column(view.columns) {
        match column.type_ {
            ViewColumnType::TEXT => break,
            ViewColumnType::LINE_NUMBER if column.opt.line_number.display => width -= lineno_column_width(column),
            _ => {}
        }
    }

    let first = width.max(1) as usize;
    let marker = if has_continuation_marker(view) { CONTINUATION_MARKER_WIDTH } else { 0 };

    let side = if view.side_by_side { scrolled_width(view) as usize } else { 0 };

    WrapWidth { first, continuation: first.saturating_sub(marker), side }
}

/// How many bytes of `text` fit into `width` columns; at least one character, so that
/// splitting always makes progress.
fn fitting_length(text: &[u8], width: usize, tab_size: i32) -> usize {
    let (mut start, mut text_width, mut trimmed) = (0, 0, 0);
    let length = utf8_length(text, &mut start, 0, &mut text_width, width.max(1), &mut trimmed, false, tab_size);

    if length == 0 && !text.is_empty() {
        return utf8proc_iterate(text).0.max(1) as usize;
    }
    length
}

/// The byte ranges of the view lines that `text` is split into; one empty range for an
/// empty text.
fn split_text(text: &[u8], width: WrapWidth, tab_size: i32) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut next = Some(0);

    std::iter::from_fn(move || {
        let start = next?;
        let width = if start > 0 { width.continuation } else { width.first };
        let end = start + fitting_length(&text[start..], width, tab_size);

        next = (end < text.len()).then_some(end);
        Some(start..end)
    })
}

/// Hands out the parts of a cell list that cover consecutive pieces of its text.
struct CellSplitter<'a> {
    cells: &'a [BoxCell],
    /// How much of `cells[0]` has been handed out.
    used: usize,
}

impl CellSplitter<'_> {
    /// The cells covering the next `length` bytes.  The empty cells at the end of the
    /// text go to the `last` piece.
    fn take(&mut self, mut length: usize, last: bool) -> Vec<BoxCell> {
        let mut taken = Vec::new();

        while let Some(cell) = self.cells.first() {
            let part = (cell.length as usize - self.used).min(length);

            if part > 0 || last {
                taken.push(BoxCell::new(cell.type_, part));
            }
            length -= part;
            self.used += part;
            if self.used < cell.length as usize {
                break;
            }
            self.cells = &self.cells[1..];
            self.used = 0;
        }
        taken
    }
}

/// The first view line of the (possibly wrapped) text line that `line` belongs to.
pub fn wrapped_line_start(view: V, line: usize) -> usize {
    let mut line = line;

    while line > 0 && view.line[line].wrapped() {
        line -= 1;
    }
    line
}

/// How many text lines the view has, i.e. the number of the last one.
pub fn numbered_lines(view: V) -> usize {
    match view.line.last() {
        Some(last) if view.wrap_width.is_some() => last.lineno() as usize,
        _ => view.lines(),
    }
}

/// The view line where text line number `lineno` (counted from 1) starts.
pub fn view_line_of(view: V, lineno: usize) -> usize {
    if view.wrap_width.is_none() {
        return lineno.saturating_sub(1);
    }
    view.line.partition_point(|line| (line.lineno() as usize) < lineno)
}

/// Append `text`, coloured by `cells` (`None`: all of it as `type_`), split over as many
/// view lines as it needs.  Returns the index of the first one.
pub fn add_wrapped_line(mut view: V, text: &[u8], type_: LineType, cells: Option<&[BoxCell]>) -> Option<usize> {
    let width = view.wrap_width.unwrap_or_else(|| text_width(view));
    let mut cells = cells.map(|cells| CellSplitter { cells, used: 0 });
    let mut first = None;

    view.wrap_width = Some(width);
    for piece in split_text(text, width, opt().tab_size) {
        let line = add_line_text_at_(view, view.lines(), &text[piece.clone()], piece.len(), type_, 1, first.is_some())?;

        if let Some(cells) = &mut cells {
            let id = view.line[line].data;

            if !view.boxes.set_cells(id, &cells.take(piece.len(), piece.end == text.len())) {
                return None;
            }
        }
        view.line[line].wrappable = true;

        match first {
            None => first = Some(line),
            Some(first) => {
                let lineno = view.line[first].lineno();

                view.line[line].set_wrapped(true);
                view.line[line].set_lineno(lineno);
            }
        }
    }

    first
}

/// The text and cells of a line that was split into `lines`.
fn join_lines(boxes: &BoxStore, lines: &[Line]) -> (Vec<u8>, Vec<BoxCell>) {
    let mut text = Vec::new();
    let mut cells: Vec<BoxCell> = Vec::new();

    for line in lines {
        let piece = boxes.get(line.data);

        text.extend_from_slice(piece.text);
        for cell in piece.cells() {
            match cells.last_mut() {
                Some(last) if last.type_ == cell.type_ => last.length += cell.length,
                _ => cells.push(*cell),
            }
        }
    }

    (text, cells)
}

/// Split the line that `lines` are the pieces of for `width`.  `None` when the box store
/// is full.
fn split_line_again(boxes: &mut BoxStore, lines: &[Line], width: WrapWidth) -> Option<Vec<Line>> {
    let (text, cells) = join_lines(boxes, lines);
    let mut cells = CellSplitter { cells: &cells, used: 0 };
    let mut split: Vec<Line> = Vec::new();

    for piece in split_text(&text, width, opt().tab_size) {
        let piece_cells = cells.take(piece.len(), piece.end == text.len());
        let data = boxes.add_cells(&text[piece], &piece_cells)?;
        let line = match split.first() {
            None => {
                let file_lineno = boxes.file_lineno(lines[0].data);

                if file_lineno != 0 {
                    boxes.set_file_lineno(data, file_lineno);
                }
                let mut line = lines[0];

                line.data = data;
                line
            }
            Some(first) => {
                let mut line = Line::new(first.type_, data);

                line.set_lineno(first.lineno());
                line.set_wrapped(true);
                line.wrappable = true;
                line
            }
        };

        split.push(line);
    }

    Some(split)
}

/// Whether the row `line` of a side-by-side diff needs only one view line.
fn row_fits(boxes: &BoxStore, line: &Line, width: WrapWidth) -> bool {
    let fits = |id: u32| {
        let text = boxes.text(id);

        fitting_length(text, width.of_side().first, opt().tab_size) == text.len()
    };

    fits(line.data)
        && match boxes.row_sides(line.data) {
            RowSides::Changed { old } => fits(old),
            _ => true,
        }
}

/// The boxes of the pieces that the text of `lines` is split into.
fn split_boxes(boxes: &mut BoxStore, lines: &[Line], width: WrapWidth) -> Option<Vec<u32>> {
    let (text, cells) = join_lines(boxes, lines);
    let mut cells = CellSplitter { cells: &cells, used: 0 };

    split_text(&text, width, opt().tab_size)
        .map(|piece| {
            let piece_cells = cells.take(piece.len(), piece.end == text.len());

            boxes.add_cells(&text[piece], &piece_cells)
        })
        .collect()
}

/// `split_line_again()` for a row of a side-by-side diff: both sides are split, and the
/// shorter one is filled up with empty pieces.
fn split_row_again(boxes: &mut BoxStore, lines: &[Line], width: WrapWidth) -> Option<Vec<Line>> {
    let first = lines[0];
    let sides = boxes.row_sides(first.data);
    let old_lines: Vec<Line> = lines
        .iter()
        .filter_map(|line| match boxes.row_sides(line.data) {
            RowSides::Changed { old } => Some(Line::new(first.type_, old)),
            _ => None,
        })
        .collect();
    let pieces = split_boxes(boxes, lines, width.of_side())?;
    let old_pieces = if old_lines.is_empty() { Vec::new() } else { split_boxes(boxes, &old_lines, width.of_side())? };

    boxes.set_file_lineno(pieces[0], boxes.file_lineno(first.data));
    if let (Some(old), Some(piece)) = (old_lines.first(), old_pieces.first()) {
        boxes.set_file_lineno(*piece, boxes.file_lineno(old.data));
    }

    /* The space of the new line goes on next to a longer old one. */
    let filler_type = pieces.last().and_then(|last| boxes.get(*last).cells().last().map(|cell| cell.type_)).unwrap_or(first.type_);

    (0..pieces.len().max(old_pieces.len()))
        .map(|index| {
            let data = match pieces.get(index) {
                Some(piece) => *piece,
                None => boxes.add(b"", filler_type)?,
            };
            let mut line = if index == 0 { first } else { Line::new(first.type_, data) };

            line.data = data;
            line.wrappable = true;
            if index > 0 {
                line.set_lineno(first.lineno());
                line.set_wrapped(true);
            }
            boxes.set_row_sides(
                data,
                match (sides, old_pieces.get(index)) {
                    (RowSides::Changed { .. }, Some(old)) => RowSides::Changed { old: *old },
                    (RowSides::Changed { .. }, None) => RowSides::OnlyNew,
                    (RowSides::Unchanged { .. }, _) if index > 0 => RowSides::Unchanged { old_lineno: 0 },
                    _ => sides,
                },
            );
            Some(line)
        })
        .collect()
}

/// Append the row `line` of a side-by-side diff, split over as many view lines as it needs.
pub fn add_wrapped_row(mut view: V, line: Line) -> bool {
    let width = view.wrap_width.unwrap_or_else(|| text_width(view));

    view.wrap_width = Some(width);
    let rows = if row_fits(&view.boxes, &line, width) { vec![line] } else { split_row_again(&mut view.boxes, &[line], width).unwrap_or_default() };
    let mut first_lineno = None;

    for row in &rows {
        let Some(added) = add_line_at(view, view.lines(), row.data, row.type_, first_lineno.is_some()) else {
            return false;
        };
        let added = &mut view.line[added];

        added.wrappable = true;
        match first_lineno {
            None => first_lineno = Some(added.lineno()),
            Some(lineno) => {
                added.set_wrapped(true);
                added.set_lineno(lineno);
            }
        }
    }

    !rows.is_empty()
}

/// The index in `new` of the piece showing the start of piece `index` of `old`; both are
/// the pieces of the same text.
fn find_same_text(boxes: &BoxStore, old: &[Line], index: usize, new: &[Line]) -> usize {
    let length = |line: &Line| boxes.text(line.data).len();
    let target: usize = old[..index].iter().map(length).sum();
    let mut end = 0;

    new.iter()
        .position(|line| {
            end += length(line);
            target < end
        })
        .unwrap_or(new.len() - 1)
}

/// Split all wrappable lines for `width`, keeping the cursor and the top of the window on
/// the same text.
fn split_lines_again(mut view: V, width: WrapWidth) {
    let tab_size = opt().tab_size;
    let old = std::mem::take(&mut view.line);
    let mut new: Vec<Line> = Vec::with_capacity(old.len());
    let old_pos = view.pos;
    let mut pos = view.pos;
    let mut old_start = 0;

    for lines in old.chunk_by(|_, next| next.wrapped()) {
        let new_start = new.len();
        let is_split = lines.len() > 1;
        let is_row = view.boxes.row_sides(lines[0].data) != RowSides::FullWidth;
        let fits = |view: V| {
            if is_row {
                return row_fits(&view.boxes, &lines[0], width);
            }
            let text = view.boxes.text(lines[0].data);
            fitting_length(text, width.first, tab_size) == text.len()
        };
        let split_again = if is_row { split_row_again } else { split_line_again };
        let split = (lines[0].wrappable && (is_split || !fits(view))).then(|| split_again(&mut view.boxes, lines, width)).flatten();

        new.extend_from_slice(split.as_deref().unwrap_or(lines));

        for (old_index, index) in [(old_pos.lineno, &mut pos.lineno), (old_pos.offset, &mut pos.offset)] {
            if (old_start..old_start + lines.len()).contains(&old_index) {
                *index = new_start + find_same_text(&view.boxes, lines, old_index - old_start, &new[new_start..]);
            }
        }
        old_start += lines.len();
    }

    for line in &mut new {
        line.set_dirty(true);
        line.set_cleareol(true);
    }

    let added = new.len().wrapping_sub(old.len());
    view.custom_lines = view.custom_lines.wrapping_add(added as u32);
    view.line = new;
    view.pos = pos;
    goto_view_line(view, pos.offset, pos.lineno);
}

/// Adapt the wrapped lines to the width that is available now.  Returns whether they
/// changed, i.e. whether the whole view has to be drawn again.
pub fn rewrap_view(mut view: V) -> bool {
    let Some(old_width) = view.wrap_width else {
        return false;
    };
    let width = text_width(view);

    if width == old_width || view.line.is_empty() {
        return false;
    }

    split_lines_again(view, width);
    view.wrap_width = Some(width);
    reset_search(view);
    if view_is_displayed(view) {
        curses::werase(view.win);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_marker(first: usize) -> WrapWidth {
        WrapWidth { first, continuation: first.saturating_sub(CONTINUATION_MARKER_WIDTH), side: first }
    }

    fn pieces(text: &str, width: usize) -> Vec<&str> {
        split_text(text.as_bytes(), with_marker(width), 8).map(|piece| &text[piece]).collect()
    }

    #[test]
    fn split_reserves_the_marker_column() {
        assert_eq!(pieces("", 4), [""]);
        assert_eq!(pieces("abcd", 4), ["abcd"]);
        assert_eq!(pieces("abcdefg", 4), ["abcd", "efg"]);
        /* A continuation as wide as the view would lose its last character. */
        assert_eq!(pieces("abcdefgh", 4), ["abcd", "efg", "h"]);
    }

    #[test]
    fn split_keeps_characters_whole() {
        assert_eq!(pieces("中文字", 5), ["中文", "字"]);
        assert_eq!(pieces("中文字", 1), ["中", "文", "字"]);
    }

    #[test]
    fn cells_follow_the_text() {
        let (plain, marked) = (LineType(1), LineType(2));
        let cells = [BoxCell::new(plain, 2), BoxCell::new(marked, 4), BoxCell::new(plain, 0)];
        let mut splitter = CellSplitter { cells: &cells, used: 0 };

        assert_eq!(splitter.take(3, false), [BoxCell::new(plain, 2), BoxCell::new(marked, 1)]);
        assert_eq!(splitter.take(3, true), [BoxCell::new(marked, 3), BoxCell::new(plain, 0)]);
    }

    #[test]
    fn splitting_again_restores_the_text() {
        let mut boxes = BoxStore::new();
        let (plain, marked) = (LineType(1), LineType(2));
        let cells = [BoxCell::new(plain, 3), BoxCell::new(marked, 6)];
        let mut line = Line::new(plain, boxes.add_cells(b"abcdefghi", &cells).unwrap());

        line.set_lineno(7);
        line.set_commit_title(true);
        line.wrappable = true;

        let narrow = split_line_again(&mut boxes, &[line], with_marker(4)).unwrap();
        assert_eq!(narrow.iter().map(|line| boxes.text(line.data)).collect::<Vec<_>>(), [&b"abcd"[..], b"efg", b"hi"]);
        assert!(narrow.iter().all(|line| line.lineno() == 7));
        assert!(narrow[1].wrapped() && !narrow[1].commit_title());

        let wide = split_line_again(&mut boxes, &narrow, with_marker(6)).unwrap();
        assert_eq!(wide.len(), 2);
        assert_eq!(find_same_text(&boxes, &narrow, 1, &wide), 0);
        assert_eq!(find_same_text(&boxes, &narrow, 2, &wide), 1);

        let whole = split_line_again(&mut boxes, &wide, with_marker(80)).unwrap();
        assert_eq!(whole.len(), 1);
        assert_eq!(boxes.get(whole[0].data).cells(), cells);
        assert!(whole[0].commit_title() && !whole[0].wrapped());
    }

    #[test]
    fn rows_are_split_on_both_sides() {
        let mut boxes = BoxStore::new();
        let (removed, added) = (LineType(1), LineType(2));
        let old = boxes.add(b"-abcdefgh", removed).unwrap();
        let mut row = Line::new(added, boxes.add(b"+xyz", added).unwrap());
        let texts = |boxes: &BoxStore, rows: &[Line]| -> Vec<(Option<Vec<u8>>, Vec<u8>)> {
            rows.iter()
                .map(|row| match boxes.row_sides(row.data) {
                    RowSides::Changed { old } => (Some(boxes.text(old).to_vec()), boxes.text(row.data).to_vec()),
                    _ => (None, boxes.text(row.data).to_vec()),
                })
                .collect()
        };

        boxes.set_file_lineno(old, 5);
        boxes.set_file_lineno(row.data, 6);
        boxes.set_row_sides(row.data, RowSides::Changed { old });
        row.wrappable = true;
        assert!(!row_fits(&boxes, &row, with_marker(4)));
        assert!(row_fits(&boxes, &row, with_marker(9)));

        let narrow = split_row_again(&mut boxes, &[row], with_marker(4)).unwrap();
        assert_eq!(
            texts(&boxes, &narrow),
            [(Some(b"-abc".to_vec()), b"+xyz".to_vec()), (Some(b"def".to_vec()), b"".to_vec()), (Some(b"gh".to_vec()), b"".to_vec())]
        );
        assert!(!narrow[0].wrapped() && narrow[1].wrapped() && narrow[2].wrapped());

        let whole = split_row_again(&mut boxes, &narrow, with_marker(80)).unwrap();
        assert_eq!(texts(&boxes, &whole), [(Some(b"-abcdefgh".to_vec()), b"+xyz".to_vec())]);
        assert_eq!(boxes.file_lineno(whole[0].data), 6);
        let RowSides::Changed { old } = boxes.row_sides(whole[0].data) else { panic!("the old line is lost") };
        assert_eq!(boxes.file_lineno(old), 5);
    }
}
