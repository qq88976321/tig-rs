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

//! draw.c / draw.h — drawing of view lines and columns.
//!
//! Integer semantics matter here: C's `VIEW_MAX_LEN()` is an `unsigned long` expression
//! (so `VIEW_MAX_LEN(view) <= 0` only holds for exactly 0) that is freely mixed with `int`
//! and `size_t`.  The conversions are reproduced with wrapping arithmetic and `as` casts
//! (`i32 as usize` sign-extends like the C conversion to `unsigned long`).

use crate::curses::{self, chtype};
use crate::display::{current_view, display};
use crate::graph::{Graph, GraphCanvas, GRAPH_COMMIT_COLOR};
use crate::io::encoding_iconv;
use crate::line::*;
use crate::options::{opt, opt_iconv_out};
use crate::refdb::{get_ref_format, Ref};
use crate::string::{
    cstr, format_buffer, get_graph_indent, string_expand_at, string_trim_end_vec, utf8_length, utf8_width, utf8_width_max, utf8_width_of, BString,
};
use crate::repo::repo_sizeof_rev;
use crate::tig::{ICONV_NONE, SIZEOF_REV, SIZEOF_STR};
use crate::types::{Author, Date, FileSize, Filename, Graphic, GraphDisplay, ViewColumnType};
use crate::util::{author_trim, mkauthor, mkdate, mkfilesize, mkmode, mkstatus, Global, Ident, Time};
use crate::wrap::rewrap_view;
use crate::view::{
    view_column_info_changed, view_column_info_update, view_column_reset, view_has_flags, BoxRef, ViewColumn, ViewColumnData, VIEW_GREP_LIKE, V,
};

/// `enum align`.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    ALIGN_LEFT,
    ALIGN_RIGHT,
}
pub use Align::*;

static PALETTE_COLORS: [LineType; 14] = [
    LINE_PALETTE_0,
    LINE_PALETTE_1,
    LINE_PALETTE_2,
    LINE_PALETTE_3,
    LINE_PALETTE_4,
    LINE_PALETTE_5,
    LINE_PALETTE_6,
    LINE_PALETTE_7,
    LINE_PALETTE_8,
    LINE_PALETTE_9,
    LINE_PALETTE_10,
    LINE_PALETTE_11,
    LINE_PALETTE_12,
    LINE_PALETTE_13,
];

/*
 * View drawing.
 */

/// The `wchgat()` of [`set_view_attr`] while a line is drawn by [`draw_view_line`].
///
/// C recolours the rest of the window line (`wchgat(win, -1, 0, color, NULL)`) on every
/// attribute change, i.e. several times per line, each time walking all cells up to the right
/// edge.  A line is written strictly left to right, so everything such a call recolours is
/// either overwritten by the text that follows or recoloured again by the next call: only
/// the last call matters, and only for the cells the text did not reach.  The calls are
/// therefore held back and one `wchgat()` from the final cursor position is done at the end
/// of the line ([`flush_view_attr`]); the first held back call marks the whole line as
/// changed, like the C call at column 0 does.  The window cells, attributes and change
/// marks end up exactly as in C.  Whenever that reasoning does not apply -- the cursor left
/// the line (text wrapped at the right edge), or the line is the last of the window, where
/// the cursor stays on the last cell instead of wrapping -- the calls are made as in C.
struct ChgatState {
    /// The window line being drawn with held back calls; -1: make the calls as C does.
    row: i32,
    /// The colour pair of the held back call; -1: none.
    color: i32,
    /// The attributes of the held back call: 0 as in C, except for the cursor line
    /// (see [`set_view_attr`]).
    attr: curses::attr_t,
}

static CHGAT: Global<ChgatState> = Global::new(ChgatState { row: -1, color: -1, attr: 0 });

/// The attributes that can be seen on a blank cell.
const BLANK_VISIBLE_ATTRS: curses::attr_t = curses::A_REVERSE | curses::A_STANDOUT | curses::A_UNDERLINE;

/// Start holding back the `wchgat()` calls for window line `row` of `view`.
#[inline]
fn defer_view_attr(view: V, row: i32) {
    let state = CHGAT.get();

    state.color = -1;
    state.row = if row >= 0 && row < curses::getmaxyx(view.win).0 - 1 { row } else { -1 };
}

/// Make the held back `wchgat()` call, if any, and return to making the calls as C does.
#[inline]
fn flush_view_attr(view: V) {
    let state = CHGAT.get();

    if state.row >= 0 && state.color >= 0 && curses::getyx(view.win).0 == state.row {
        curses::wchgat(view.win, -1, state.attr, state.color);
    }
    state.row = -1;
    state.color = -1;
}

/// To be called before `text` is written: a control character can move the cursor backwards
/// (`\r`, `\b`), which breaks the left-to-right assumption of [`ChgatState`].  Make the held
/// back call now -- at this point that is what C has done -- and go on like C.
#[inline]
fn write_guard_view_attr(view: V, text: &[u8]) {
    if CHGAT.get().row >= 0 && text.iter().any(|&c| c < 0x20) {
        flush_view_attr(view);
    }
}

#[inline]
fn set_view_attr(mut view: V, type_: LineType) {
    if !view.line[view.curline].selected() && view.curtype != type_ {
        /* get_view_attr() and get_view_color() from a single line info lookup. */
        let info = get_line_info(Some(view.keymap.expect("view keymap").name), type_);
        let color = color_id(info.color_pair);
        let state = CHGAT.get();
        /* Upstream issue #1279: C recolours the rest of the line with the colour pair only
         * (attribute 0), so a cursor defined by an attribute instead of a background
         * colour (`color cursor default default reverse`) covered just the text.  The
         * cursor line takes its visible attributes along to the right edge. */
        let fill = if type_ == LINE_CURSOR || type_ == LINE_CURSOR_BLUR {
            info.attr as curses::attr_t & BLANK_VISIBLE_ATTRS
        } else {
            0
        };

        curses::wattrset(view.win, curses::COLOR_PAIR(color) | info.attr as curses::attr_t);
        if state.row >= 0 && curses::getyx(view.win).0 == state.row {
            if state.color < 0 {
                curses::touchline(view.win, state.row, 1);
            }
            state.color = color;
            state.attr = fill;
        } else {
            /* Not (or no longer) on the line: whatever was held back for it has been
             * overwritten up to the right edge. */
            state.row = -1;
            state.color = -1;
            curses::wchgat(view.win, -1, fill, color);
        }
        view.curtype = type_;
    }
}

/// C `VIEW_MAX_LEN(view)` (type `unsigned long`).
#[inline]
fn view_max_len(view: V) -> usize {
    (view.width as usize).wrapping_add(view.pos.col).wrapping_sub(view.col)
}

/// C `VIEW_MAX_LEN(view) <= 0`.
#[inline]
fn view_is_full(view: V) -> bool {
    view_max_len(view) == 0
}

/// C `draw_chars(view, type, string, length, max_width, use_tilde)`: `string` is the text
/// (C: `length` bytes, or up to the NUL for `length == -1`).
fn draw_chars(mut view: V, type_: LineType, string: &[u8], max_width: i32, use_tilde: bool) -> bool {
    let mut col: i32 = 0;
    let mut trimmed: i32 = 0;
    let skip = if view.pos.col > view.col { view.pos.col - view.col } else { 0 };

    if max_width <= 0 {
        return view_is_full(view);
    }

    let mut string = string;
    let iconv_out = *opt_iconv_out();
    if iconv_out != ICONV_NONE {
        string = cstr(encoding_iconv(iconv_out, string));
    }

    let mut start = 0;
    let len = utf8_length(string, &mut start, skip, &mut col, max_width as usize, &mut trimmed, use_tilde, opt().tab_size);

    set_view_attr(view, type_);
    if len > 0 {
        let text = &string[start..];

        write_guard_view_attr(view, &text[..(len as usize).min(text.len())]);
        curses::waddnstr(view.win, text, len as i32);
    }

    if trimmed != 0 && use_tilde {
        let delimiter = opt().truncation_delimiter.unwrap_or(b"~");

        set_view_attr(view, LINE_DELIMITER);
        write_guard_view_attr(view, delimiter);
        curses::waddstr(view.win, delimiter);
        col += 1;
    }

    view.col = view.col.wrapping_add(col as usize);
    view_is_full(view)
}

fn draw_space(view: V, type_: LineType, max: i32, spaces: i32) -> bool {
    static SPACE: [u8; 20] = *b"                    ";

    let mut spaces = max.min(spaces);

    while spaces > 0 {
        let len = spaces.min(SPACE.len() as i32);

        if draw_chars(view, type_, &SPACE, len, false) {
            return true;
        }
        spaces -= len;
    }

    view_is_full(view)
}

/// C `static char text[SIZEOF_STR]` of `draw_text_expanded()`.
static EXPANDED_TEXT: Global<BString> = Global::new(Vec::new());

/// C `draw_text_expanded(view, type, string, length, max_width, use_tilde)`: `string` is
/// the text (C: `length` bytes); as in C it ends at the first NUL.
fn draw_text_expanded(view: V, type_: LineType, string: &[u8], max_width: i32, use_tilde: bool) -> bool {
    draw_text_expanded_at(view, type_, string, max_width, use_tilde, &mut 0)
}

/// `draw_text_expanded()` for a piece of a line that starts at the display column
/// `text_column` of the line, which is advanced past the piece.
fn draw_text_expanded_at(view: V, type_: LineType, string: &[u8], max_width: i32, use_tilde: bool, text_column: &mut usize) -> bool {
    let text = EXPANDED_TEXT.get();
    let mut string = string;
    let mut max_width = max_width;

    loop {
        let pos = string_expand_at(text, SIZEOF_STR, string, opt().tab_size, text_column);
        let col = view.col;

        if draw_chars(view, type_, text, max_width, use_tilde) {
            return true;
        }
        string = &string[pos..];
        max_width = (max_width as usize).wrapping_sub(view.col.wrapping_sub(col)) as i32;

        if string.is_empty() || string[0] == 0 {
            break;
        }
    }

    view_is_full(view)
}

#[inline]
fn draw_textn(view: V, type_: LineType, string: &[u8]) -> bool {
    draw_text_expanded(view, type_, string, view_max_len(view) as i32, false)
}

/* The draw functions return true when the line is full (nothing more can be drawn). */

pub fn draw_text(view: V, type_: LineType, string: &[u8]) -> bool {
    draw_textn(view, type_, string)
}

fn draw_text_overflow(view: V, text: &[u8], type_: LineType, overflow_length: i32, offset: i32) -> bool {
    let mut text = cstr(text);
    let mut type_ = type_;
    let on = overflow_length > 0;

    if on {
        let overflow = overflow_length.wrapping_add(offset);
        let max = view_max_len(view).min(overflow as usize) as i32;
        let mut tmp = 0;
        let mut text_width: i32 = 0;
        let mut trimmed: i32 = 0;
        let len = utf8_length(text, &mut tmp, 0, &mut text_width, max as usize, &mut trimmed, false, 1);

        if draw_text_expanded(view, type_, text, text_width, max < overflow) {
            return true;
        }

        text = &text[len.min(text.len())..];
        type_ = LINE_OVERFLOW;
    }

    if !text.is_empty() && draw_text(view, type_, text) {
        return true;
    }

    view_is_full(view)
}

/// C `draw_formatted(view, type, format, ...)` with the text already formatted (see
/// `draw_formatted!`).
pub fn draw_formatted(view: V, type_: LineType, text: &[u8]) -> bool {
    /* FORMAT_BUFFER(text, sizeof(text), format, retval, true): longer texts are cut to
     * SIZEOF_STR - 1 bytes ending in "...". */
    if text.len() < SIZEOF_STR {
        return draw_text(view, type_, text);
    }

    let mut buf = text.to_vec();
    let retval = format_buffer(&mut buf, SIZEOF_STR, true);

    if retval >= 0 {
        draw_text(view, type_, &buf)
    } else {
        view_is_full(view)
    }
}

/// C `draw_graphic(view, type, graphic, size, separator)`; `size` is `graphic.len()`.
pub fn draw_graphic(mut view: V, type_: LineType, graphic: &[chtype], separator: bool) -> bool {
    let skip = if view.pos.col > view.col { view.pos.col - view.col } else { 0 };
    let max = view_max_len(view) as i32;
    let mut size = graphic.len();

    if (max as usize) < size {
        size = max as usize;
    }

    set_view_attr(view, type_);
    /* Using waddch() instead of waddnstr() ensures that
     * they'll be rendered correctly for the cursor line. */
    let mut i = skip as i32;
    while (i as usize) < size {
        curses::waddch(view.win, graphic[i as usize]);
        i += 1;
    }

    view.col = view.col.wrapping_add(size);
    if separator {
        if size < max as usize && skip <= size {
            curses::waddch(view.win, b' ' as chtype);
        }
        view.col = view.col.wrapping_add(1);
    }

    view_is_full(view)
}

/// C `draw_field(view, type, text, width, align, trim)`; `text` `None` is C `NULL`.
pub fn draw_field(view: V, type_: LineType, text: Option<&[u8]>, width: i32, align: Align, trim: bool) -> bool {
    let mut max = view_max_len(view).min(width.wrapping_add(1) as usize) as i32;
    let mut col = view.col as i32;

    let Some(text) = text else {
        return draw_space(view, type_, max, max);
    };
    let text = cstr(text);

    if align == ALIGN_RIGHT {
        let textlen = utf8_width_max(text, max);
        let leftpad = max.wrapping_sub(textlen).wrapping_sub(1);

        if leftpad > 0 {
            if draw_space(view, type_, leftpad, leftpad) {
                return true;
            }
            max -= leftpad;
            col = col.wrapping_add(leftpad);
        }
    }

    draw_chars(view, type_, text, max.wrapping_sub(1), trim)
        || draw_space(view, type_, (max as usize).wrapping_sub(view.col.wrapping_sub(col as usize)) as i32, max)
}

fn draw_date(view: V, column: &ViewColumn, time: Option<&Time>) -> bool {
    let opt = &column.opt.date;
    let date = opt.display;

    if date == Date::NO {
        return false;
    }

    let text = mkdate(time, date, opt.local, opt.format);
    let align = if date == Date::RELATIVE || date == Date::RELATIVE_COMPACT { ALIGN_RIGHT } else { ALIGN_LEFT };

    draw_field(view, LINE_DATE, Some(text), column.width, align, false)
}

fn draw_author(view: V, column: &ViewColumn, author: Option<&'static Ident>) -> bool {
    let trim = author_trim(column.width);

    if column.opt.author.display == Author::NO {
        return false;
    }

    let text = mkauthor(author, column.opt.author.width.max(column.opt.author.maxwidth), column.opt.author.display);

    draw_field(view, LINE_AUTHOR, Some(text), column.width, ALIGN_LEFT, trim)
}

fn draw_committer(view: V, column: &ViewColumn, committer: Option<&'static Ident>) -> bool {
    let trim = author_trim(column.width);

    if column.opt.committer.display == Author::NO {
        return false;
    }

    let text = mkauthor(committer, column.opt.committer.width.max(column.opt.committer.maxwidth), column.opt.committer.display);

    draw_field(view, LINE_COMMITTER, Some(text), column.width, ALIGN_LEFT, trim)
}

/// Bob Jenkins' `mix()` as used by libiberty's `iterative_hash()`.
#[inline(always)]
fn mix(a: &mut u32, b: &mut u32, c: &mut u32) {
    *a = a.wrapping_sub(*b).wrapping_sub(*c) ^ (*c >> 13);
    *b = b.wrapping_sub(*c).wrapping_sub(*a) ^ (*a << 8);
    *c = c.wrapping_sub(*a).wrapping_sub(*b) ^ (*b >> 13);
    *a = a.wrapping_sub(*b).wrapping_sub(*c) ^ (*c >> 12);
    *b = b.wrapping_sub(*c).wrapping_sub(*a) ^ (*a << 16);
    *c = c.wrapping_sub(*a).wrapping_sub(*b) ^ (*b >> 5);
    *a = a.wrapping_sub(*b).wrapping_sub(*c) ^ (*c >> 3);
    *b = b.wrapping_sub(*c).wrapping_sub(*a) ^ (*a << 10);
    *c = c.wrapping_sub(*a).wrapping_sub(*b) ^ (*b >> 15);
}

/// `iterative_hash(k, length, initval)` of compat/hashtab.c.
fn iterative_hash(k: &[u8], initval: u32) -> u32 {
    let length = k.len() as u32;
    let word = |k: &[u8]| k[0] as u32 | (k[1] as u32) << 8 | (k[2] as u32) << 16 | (k[3] as u32) << 24;
    let mut a: u32 = 0x9e3779b9; /* the golden ratio; an arbitrary value */
    let mut b: u32 = 0x9e3779b9;
    let mut c: u32 = initval; /* the previous hash value */
    let mut k = k;

    /* handle most of the key */
    while k.len() >= 12 {
        a = a.wrapping_add(word(&k[0..4]));
        b = b.wrapping_add(word(&k[4..8]));
        c = c.wrapping_add(word(&k[8..12]));
        mix(&mut a, &mut b, &mut c);
        k = &k[12..];
    }

    /* handle the last 11 bytes; the first byte of c is reserved for the length */
    c = c.wrapping_add(length);
    for (i, &byte) in k.iter().enumerate() {
        let byte = byte as u32;
        match i {
            0..=3 => a = a.wrapping_add(byte << (8 * i)),
            4..=7 => b = b.wrapping_add(byte << (8 * (i - 4))),
            _ => c = c.wrapping_add(byte << (8 * (i - 7))),
        }
    }
    mix(&mut a, &mut b, &mut c);

    c
}

fn draw_id(view: V, column: &ViewColumn, id: Option<&[u8]>) -> bool {
    let mut type_ = LINE_ID;

    if !column.opt.id.display {
        return false;
    }

    if let (true, Some(id)) = (column.opt.id.color, id) {
        /* C hashes the REPO_INFO_SIZEOF_REV - 1 bytes of the `char id[SIZEOF_REV]` array. */
        let mut key = [0u8; SIZEOF_REV - 1];
        let key = &mut key[..repo_sizeof_rev() - 1];
        let id = cstr(id);
        let len = id.len().min(key.len());

        key[..len].copy_from_slice(&id[..len]);
        let color = iterative_hash(key, 0);

        type_ = PALETTE_COLORS[color as usize % PALETTE_COLORS.len()];
    }

    draw_field(view, type_, id, column.width, ALIGN_LEFT, false)
}

fn draw_filename(view: V, column: &ViewColumn, filename: Option<&[u8]>, mode: libc::mode_t) -> bool {
    let width: usize = filename.map_or(0, |filename| utf8_width(cstr(filename)) as usize);
    let trim = width >= column.width as usize;
    /* Note, type for filename field is independent from line->type. */
    let type_ = if mode & libc::S_IFMT == libc::S_IFDIR { LINE_DIRECTORY } else { LINE_FILE };
    let column_width = if column.width != 0 { column.width } else { width as i32 };

    if column.opt.file_name.display == Filename::NO {
        return false;
    }

    draw_field(view, type_, filename, column_width, ALIGN_LEFT, trim)
}

fn draw_file_size(view: V, column: &ViewColumn, size: u64, mode: libc::mode_t) -> bool {
    if column.width == 0 || column.opt.file_size.display == FileSize::NO {
        return false;
    }

    let str = if mode & libc::S_IFMT == libc::S_IFREG { Some(mkfilesize(size, column.opt.file_size.display)) } else { None };

    draw_field(view, LINE_FILE_SIZE, str, column.width, ALIGN_RIGHT, false)
}

fn draw_mode(view: V, column: &ViewColumn, mode: libc::mode_t) -> bool {
    if column.width == 0 || !column.opt.mode.display {
        return false;
    }

    let str = mkmode(mode);

    draw_field(view, LINE_MODE, Some(str.as_bytes()), column.width, ALIGN_LEFT, false)
}

/// C `string_format(number, "%<digits>u", lineno)` into `char number[10]`: the number
/// right aligned in `digits` columns, cut to the 9 bytes that fit the buffer.  Returns the
/// length of the text in `number`.
#[inline]
fn format_lineno(number: &mut [u8; 20], digits: usize, lineno: u32) -> usize {
    let mut tmp = [0u8; 10];
    let mut ndigits = 0;
    let mut value = lineno;

    loop {
        tmp[ndigits] = b'0' + (value % 10) as u8;
        ndigits += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }

    let len = digits.max(ndigits);
    let pad = len - ndigits;

    number[..pad].fill(b' ');
    for i in 0..ndigits {
        number[pad + i] = tmp[ndigits - 1 - i];
    }

    len.min(9)
}

/// The digits that fit into the line number column.
fn lineno_digits(column: &ViewColumn) -> i32 {
    column.width.max(column.opt.line_number.width).clamp(3, 9)
}

/// Width of the line drawn after the line number and the space behind it.
const LINENO_SEPARATOR_WIDTH: i32 = 2;

/// The columns that a displayed line number takes, including its separator.
pub fn lineno_column_width(column: &ViewColumn) -> i32 {
    lineno_digits(column) + LINENO_SEPARATOR_WIDTH
}

fn draw_lineno_custom(view: V, column: &ViewColumn, lineno: u32) -> bool {
    let mut number = [0u8; 20];
    let digits3: usize = lineno_digits(column) as usize;
    let max = view_max_len(view).min(digits3) as i32;
    let opts = &column.opt.line_number;
    let interval = if opts.interval > 0 { opts.interval } else { 5 };

    if !column.opt.line_number.display {
        return false;
    }

    if lineno == 1 || (lineno % interval as u32) == 0 {
        let len = format_lineno(&mut number, digits3, lineno);

        draw_chars(view, LINE_LINE_NUMBER, &number[..len], max, true);
    } else {
        draw_space(view, LINE_LINE_NUMBER, max, digits3 as i32);
    }

    match opt().line_graphics {
        Graphic::ASCII => draw_chars(view, LINE_DEFAULT, b"| ", 2, false),
        Graphic::DEFAULT => draw_graphic(view, LINE_DEFAULT, &[curses::ACS_VLINE()], true),
        Graphic::UTF_8 => draw_chars(view, LINE_DEFAULT, "│ ".as_bytes(), 2, false),
    }
}

pub fn draw_lineno(view: V, column: &ViewColumn, lineno: u32, add_offset: bool) -> bool {
    let mut lineno = lineno.wrapping_add(1);

    if add_offset {
        lineno = lineno.wrapping_add(view.pos.offset as u32);
    }
    draw_lineno_custom(view, column, lineno)
}

fn draw_ref(view: V, column: &ViewColumn, ref_: Option<&Ref>) -> bool {
    let type_ = match ref_ {
        Some(ref_) if ref_.valid => get_line_type_from_ref(ref_),
        _ => LINE_DEFAULT,
    };
    let name = ref_.map(|ref_| ref_.name());

    draw_field(view, type_, name, column.width, ALIGN_LEFT, false)
}

/// Scratch buffer for the formatted ref names of `draw_refs()`.
static REF_TEXT: Global<BString> = Global::new(Vec::new());

fn draw_refs(view: V, column: &ViewColumn, refs: Option<&'static Ref>) -> bool {
    let mut refs = refs;

    while let Some(ref_) = refs {
        refs = ref_.next();

        let type_ = get_line_type_from_ref(ref_);
        let format = get_ref_format(&opt().reference_format, ref_);

        if cstr(&format.start) == b"hide:" && cstr(&format.end).is_empty() {
            continue;
        }

        /* draw_formatted(view, type, "%s%s%s", format->start, ref->name, format->end) */
        let text = REF_TEXT.get();
        text.clear();
        text.extend_from_slice(cstr(&format.start));
        text.extend_from_slice(cstr(ref_.name()));
        text.extend_from_slice(cstr(&format.end));
        if draw_formatted(view, type_, text) {
            return true;
        }

        if draw_text(view, LINE_DEFAULT, b" ") {
            return true;
        }
    }

    false
}

fn draw_status(view: V, column: &ViewColumn, type_: LineType, status: Option<u8>) -> bool {
    let label = mkstatus(status.unwrap_or(0), column.opt.status.display);

    draw_field(view, type_, Some(label), column.width, ALIGN_LEFT, false)
}

/*
 * Revision graph
 */

#[inline]
fn get_graph_color(color_id: i32) -> LineType {
    if color_id == GRAPH_COMMIT_COLOR {
        return LINE_GRAPH_COMMIT;
    }
    /* assert(color_id < ARRAY_SIZE(palette_colors)); (NDEBUG) */
    PALETTE_COLORS[color_id as usize]
}

fn draw_graph(view: V, graph: &Graph, canvas: &GraphCanvas) -> bool {
    /* graph->foreach_symbol(graph, canvas, fns[opt_line_graphics], view) with the three
     * iterator callbacks (draw_graph_ascii, draw_graph_chtype, draw_graph_utf8) inlined. */
    let line_graphics = opt().line_graphics;

    for (i, &symbol) in graph.symbols(canvas).iter().enumerate() {
        let first = (i == 0) as usize;
        let color = get_graph_color(symbol.color_id());

        let done = match line_graphics {
            Graphic::ASCII => {
                let chars = graph.symbol_to_ascii(symbol);

                draw_text(view, color, &chars[first..])
            }
            Graphic::DEFAULT => {
                let chars = graph.symbol_to_chtype(symbol);

                draw_graphic(view, color, &chars[first..], false)
            }
            Graphic::UTF_8 => {
                let chars = graph.symbol_to_utf8(symbol);

                draw_text(view, color, &chars[first..])
            }
        };

        if done {
            break;
        }
    }

    draw_text(view, LINE_DEFAULT, b" ")
}

fn draw_commit_title(
    view: V,
    column: &ViewColumn,
    type_: LineType,
    graph: Option<&Graph>,
    graph_canvas: Option<&GraphCanvas>,
    refs: Option<&'static Ref>,
    commit_title: Option<&[u8]>,
) -> bool {
    if !column.opt.commit_title.display {
        return false;
    }
    if column.opt.commit_title.graph != GraphDisplay::NO {
        if let (Some(graph), Some(graph_canvas)) = (graph, graph_canvas) {
            if draw_graph(view, graph, graph_canvas) {
                return true;
            }
        }
    }
    if column.opt.commit_title.refs && refs.is_some() && draw_refs(view, column, refs) {
        return true;
    }
    draw_text_overflow(view, commit_title.unwrap_or(b""), type_, column.opt.commit_title.overflow, 0)
}

/// The text of a box cell as C's `draw_textn(view, cell->type, text, length)` sees it:
/// `length` bytes from `offset`, the rest of the string for the special value -1, nothing
/// for other non-positive lengths.
#[inline]
fn box_cell_text<'a>(box_: &BoxRef<'a>, offset: usize, length: isize) -> &'a [u8] {
    let text = &box_.text[offset.min(box_.text.len())..];

    if length == -1 {
        text
    } else if length <= 0 {
        &text[..0]
    } else {
        &text[..(length as usize).min(text.len())]
    }
}

/// The generic `ops.draw`: draw line index `line` at screen row `lineno` column by column.
pub fn view_column_draw(view: V, line: usize, lineno: u32) -> bool {
    let mut column = view.columns;
    let mut column_data = ViewColumnData::new();

    match view.ops.get_column_data {
        Some(get_column_data) if get_column_data(view, line, &mut column_data) => {}
        _ => return true,
    }

    if !column_data.section.is_null() {
        column = column_data.section;
    }

    let line = view.line[line];

    while let Some(col) = unsafe { column.as_ref() } {
        let mode = column_data.mode.unwrap_or(0);

        column = col.next;
        let column = col;

        if column.hidden {
            continue;
        }

        match column.type_ {
            ViewColumnType::DATE => {
                if draw_date(view, column, column_data.date.as_ref()) {
                    return true;
                }
            }

            ViewColumnType::AUTHOR => {
                if draw_author(view, column, column_data.author) {
                    return true;
                }
            }

            ViewColumnType::COMMITTER => {
                if draw_committer(view, column, column_data.committer) {
                    return true;
                }
            }

            ViewColumnType::REF => {
                if draw_ref(view, column, column_data.ref_) {
                    return true;
                }
            }

            ViewColumnType::ID => {
                if draw_id(view, column, column_data.id) {
                    return true;
                }
            }

            ViewColumnType::LINE_NUMBER => {
                /* Avoid corrupting line numbers (which actually are search results)
                 * in grep mode by special-treating that view. */
                let number = match column_data.line_number {
                    Some(line_number) => line_number as u32,
                    None => lineno,
                };

                if draw_lineno(view, column, number, !view_has_flags(view, VIEW_GREP_LIKE)) {
                    return true;
                }
            }

            ViewColumnType::MODE => {
                if draw_mode(view, column, mode) {
                    return true;
                }
            }

            ViewColumnType::FILE_SIZE => {
                if draw_file_size(view, column, column_data.file_size.unwrap_or(0), mode) {
                    return true;
                }
            }

            ViewColumnType::COMMIT_TITLE => {
                let type_ = if line.type_ == LINE_MAIN_ANNOTATED { LINE_MAIN_ANNOTATED } else { LINE_MAIN_COMMIT };

                if draw_commit_title(
                    view,
                    column,
                    type_,
                    column_data.graph,
                    column_data.graph_canvas.as_ref(),
                    column_data.refs,
                    column_data.commit_title,
                ) {
                    return true;
                }
            }

            ViewColumnType::FILE_NAME => {
                if draw_filename(view, column, column_data.file_name, mode) {
                    return true;
                }
            }

            ViewColumnType::SECTION => {
                if draw_text(view, column.opt.section.type_, column.opt.section.text.unwrap_or(b"")) {
                    return true;
                }
            }

            ViewColumnType::STATUS => {
                if draw_status(view, column, line.type_, column_data.status) {
                    return true;
                }
            }

            ViewColumnType::TEXT => {
                let type_ = line.type_;
                let mut text: &[u8] = column_data.text.unwrap_or(b"");
                let mut indent: usize = 0;

                if line.wrapped() && draw_text(view, LINE_DELIMITER, b"+") {
                    return true;
                }

                if line.graph_indent() {
                    let string = cstr(text);

                    indent = get_graph_indent(string);

                    /* draw_text_expanded(view, LINE_DEFAULT, text, -1, indent, false) */
                    if draw_text_expanded(view, LINE_DEFAULT, string, indent as i32, false) {
                        return true;
                    }
                    text = &text[indent..];
                }

                if line.commit_title() {
                    if draw_text_overflow(view, text, LINE_DEFAULT, column.opt.text.commit_title_overflow, 4) {
                        return true;
                    }
                } else if let Some(box_) = &column_data.box_ {
                    let mut offset: usize = 0;
                    let mut text_column = 0;

                    for cell in box_.cells() {
                        let mut length = cell.length as isize;

                        if indent != 0 {
                            offset = offset.wrapping_add(indent);
                            length -= indent as isize;
                            indent = 0;
                        }

                        if draw_text_expanded_at(
                            view,
                            cell.type_,
                            box_cell_text(box_, offset, length),
                            view_max_len(view) as i32,
                            false,
                            &mut text_column,
                        ) {
                            return true;
                        }

                        offset = offset.wrapping_add(length as usize);
                    }
                } else if draw_text(view, type_, text) {
                    return true;
                }
            }
        }
    }

    true
}

/// The window text read back by `draw_view_line_search_result()` (C: `malloc()`ed).
static SEARCH_RESULT_BUF: Global<BString> = Global::new(Vec::new());

#[inline(never)]
fn draw_view_line_search_result(view: V, lineno: u32) {
    let bufsize = (view.width as usize).wrapping_mul(4);
    let buf = SEARCH_RESULT_BUF.get();
    let mut pmatch = [libc::regmatch_t { rm_so: 0, rm_eo: 0 }; 1];
    let mut bufpos: libc::regoff_t = 0;

    if curses::mvwinnstr(view.win, lineno as i32, 0, buf, bufsize as i32) == curses::ERR {
        return;
    }

    string_trim_end_vec(buf);
    let bufsize = buf.len();
    /* NUL terminate for regexec(). */
    buf.push(0);

    let Some(regex) = view.regex.as_deref() else {
        return;
    };
    let regex: *const libc::regex_t = regex;

    while (bufpos as usize) < bufsize
        && unsafe { libc::regexec(regex, buf.as_ptr().add(bufpos as usize) as *const libc::c_char, pmatch.len(), pmatch.as_mut_ptr(), 0) } == 0
    {
        let start = pmatch[0].rm_so;
        let end = pmatch[0].rm_eo;

        if start == -1 || end <= 0 || end <= start {
            break;
        }

        let match_start = (bufpos + start) as usize;
        let match_end = (bufpos + end) as usize;
        let info = get_line_info(Some(view.keymap.expect("view keymap").name), LINE_SEARCH_RESULT);
        let color = color_id(info.color_pair);

        curses::mvwchgat(
            view.win,
            lineno as i32,
            utf8_width_of(&buf[..match_start], -1),
            utf8_width_of(&buf[match_start..match_end], -1),
            curses::COLOR_PAIR(color) | info.attr as curses::attr_t,
            color,
        );

        bufpos += end;
    }
}

pub fn draw_view_line(mut view: V, lineno: u32) -> bool {
    let index = view.pos.offset.wrapping_add(lineno as usize);
    let selected = index == view.pos.lineno;

    /* FIXME: Disabled during code split.
    assert(view_is_displayed(view));
    */

    if index >= view.lines() {
        return false;
    }

    curses::wmove(view.win, lineno as i32, 0);
    if view.line[index].cleareol() {
        curses::wclrtoeol(view.win);
    }
    view.col = 0;
    view.curline = index;
    view.curtype = LINE_NONE;
    {
        let line = &mut view.line[index];

        line.set_selected(false);
        line.set_dirty(false);
        line.set_cleareol(false);
    }

    defer_view_attr(view, lineno as i32);
    if selected {
        set_view_attr(view, if display()[current_view()] == Some(view) { LINE_CURSOR } else { LINE_CURSOR_BLUR });
        view.line[index].set_selected(true);
        /* Selecting may do anything (it does not draw): no call is held back across it. */
        flush_view_attr(view);
        (view.ops.select)(view, index);
        defer_view_attr(view, lineno as i32);
    }

    let ok = (view.ops.draw)(view, index, lineno);
    flush_view_attr(view);

    if ok && index < view.lines() && view.line[index].search_result() && !cstr(&view.grep).is_empty() {
        draw_view_line_search_result(view, lineno);
    }

    ok
}

pub fn redraw_view_dirty(view: V) {
    let mut dirty = false;
    let mut lineno: i32 = 0;

    while lineno < view.height {
        let index = view.pos.offset.wrapping_add(lineno as usize);

        if index >= view.lines() {
            break;
        }
        if !view.line[index].dirty() {
            lineno += 1;
            continue;
        }
        dirty = true;
        if !draw_view_line(view, lineno as u32) {
            break;
        }
        lineno += 1;
    }

    if !dirty {
        return;
    }
    curses::wnoutrefresh(view.win);
}

pub fn redraw_view_from(view: V, lineno: i32) {
    let mut lineno = lineno;

    /* assert(0 <= lineno && lineno < view->height); (NDEBUG) */

    if !view.columns.is_null() && view_column_info_changed(view, false) {
        view_column_reset(view);
        let mut i = 0;
        while i < view.lines() {
            view_column_info_update(view, i);
            i += 1;
        }
    }

    if rewrap_view(view) {
        lineno = 0;
    }

    while lineno < view.height {
        if !draw_view_line(view, lineno as u32) {
            break;
        }
        lineno += 1;
    }

    curses::wnoutrefresh(view.win);
}

pub fn redraw_view(view: V) {
    curses::werase(view.win);
    redraw_view_from(view, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lineno_format() {
        for digits in 3..=9usize {
            for &lineno in &[0u32, 1, 5, 9, 10, 99, 100, 999, 1000, 12345, 999999, 16777215, 123456789, 1234567890, u32::MAX] {
                let mut number = [0u8; 20];
                let len = format_lineno(&mut number, digits, lineno);

                /* snprintf(number, 10, "%<digits>u", lineno) */
                let mut expect = [0u8; 10];
                let fmt = format!("%{}u\0", digits);
                unsafe {
                    libc::snprintf(expect.as_mut_ptr() as *mut libc::c_char, expect.len(), fmt.as_ptr() as *const libc::c_char, lineno);
                }
                assert_eq!(&number[..len], cstr(&expect), "digits {} lineno {}", digits, lineno);
            }
        }
    }

    #[test]
    fn hash() {
        /* Reference values from compat/hashtab.c's iterative_hash(key, 40, 0). */
        assert_eq!(iterative_hash(&[0u8; 40], 0), HASH_ZERO);
        assert_eq!(iterative_hash(b"0123456789abcdef0123456789abcdef01234567", 0), HASH_HEX);
        assert_eq!(iterative_hash(b"da39a3ee5e6b4b0d3255bfef95601890afd80709", 0), HASH_SHA);
        assert_eq!(iterative_hash(b"", 0), HASH_EMPTY);
        assert_eq!(iterative_hash(b"abcdefghijk", 7), HASH_11);
        assert_eq!(iterative_hash(b"abcdefghijklm", 7), HASH_13);
    }

    const HASH_ZERO: u32 = 3993880377;
    const HASH_HEX: u32 = 3467103851;
    const HASH_SHA: u32 = 3004544955;
    const HASH_EMPTY: u32 = 3175731469;
    const HASH_11: u32 = 615518076;
    const HASH_13: u32 = 3014939900;
}
