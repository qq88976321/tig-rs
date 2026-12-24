//! draw.c / draw.h — drawing of view lines and columns.

use crate::curses::chtype;
use crate::line::LineType;
use crate::view::{ViewColumn, V};

/// `enum align`.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    ALIGN_LEFT,
    ALIGN_RIGHT,
}
pub use Align::*;

/* The draw functions return true when the line is full (nothing more can be drawn). */

pub fn draw_text(view: V, type_: LineType, string: &[u8]) -> bool {
    todo!("draw_text")
}

/// C `draw_formatted(view, type, format, ...)` with the text already formatted (see
/// `draw_formatted!`).
pub fn draw_formatted(view: V, type_: LineType, text: &[u8]) -> bool {
    todo!("draw_formatted")
}

/// C `draw_graphic(view, type, graphic, size, separator)`; `size` is `graphic.len()`.
pub fn draw_graphic(view: V, type_: LineType, graphic: &[chtype], separator: bool) -> bool {
    todo!("draw_graphic")
}

/// C `draw_field(view, type, text, width, align, trim)`; `text` `None` is C `NULL`.
pub fn draw_field(view: V, type_: LineType, text: Option<&[u8]>, width: i32, align: Align, trim: bool) -> bool {
    todo!("draw_field")
}

pub fn draw_lineno(view: V, column: &ViewColumn, lineno: u32, add_offset: bool) -> bool {
    todo!("draw_lineno")
}

/// The generic `ops.draw`: draw line index `line` at screen row `lineno` column by column.
pub fn view_column_draw(view: V, line: usize, lineno: u32) -> bool {
    todo!("view_column_draw")
}

pub fn redraw_view(view: V) {
    todo!("redraw_view")
}

pub fn redraw_view_from(view: V, lineno: i32) {
    todo!("redraw_view_from")
}

pub fn redraw_view_dirty(view: V) {
    todo!("redraw_view_dirty")
}

pub fn draw_view_line(view: V, lineno: u32) -> bool {
    todo!("draw_view_line")
}
