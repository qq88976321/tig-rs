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

//! Hand-written bindings to ncursesw (6.x, non-reentrant, `NCURSES_OPAQUE`); `build.rs` finds
//! the library and `tests/curses_abi.rs` compares them with its headers.
//!
//! Only what tig uses.  Conventions:
//!
//! * Function names, argument order and return values are those of C (`OK`/`ERR` ints).
//!   The wrappers are *safe* functions taking raw `*mut WINDOW` handles (the same contract
//!   as C: pass a live window), so ported code reads like the original.
//! * C macros are small functions: `getmaxyx(win) -> (y, x)`, `getyx`, `getbegyx`,
//!   `COLOR_PAIR(n)`, `KEY_F(n)`, `ACS_HLINE()` ..., `stdscr()`, `COLS()`, `LINES()`.
//! * Text is passed as `&[u8]` with an explicit length; nothing needs NUL termination:
//!   `waddnstr(win, text, n)` (`n < 0` = all of `text`), `waddstr(win, text)`,
//!   `mvwaddstr`.  `wprintw`/`mvwprintw` have no binding: format with `bformat!` and use
//!   `waddstr`/`mvwaddstr` (that is what ncurses does internally).
//! * `mvwinnstr(win, y, x, &mut buf, n)` fills a `Vec<u8>` (length = bytes read).
//! * Constants were generated from `/usr/include/curses.h` with a C program
//!   (`chtype`/`attr_t`/`mmask_t` are 32 bit, `NCURSES_MOUSE_VERSION` 2).

#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, clippy::missing_safety_doc)]

use libc::{c_char, c_int, c_short, c_void, FILE};

pub type chtype = u32;
pub type attr_t = chtype;
pub type mmask_t = u32;

/// Opaque `WINDOW`.
#[repr(C)]
pub struct WINDOW {
    _opaque: [u8; 0],
}

/// Opaque `SCREEN`.
#[repr(C)]
pub struct SCREEN {
    _opaque: [u8; 0],
}

/// `MEVENT` (mouse event).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MEVENT {
    /// ID to distinguish multiple devices
    pub id: c_short,
    /// event coordinates (character-cell)
    pub x: c_int,
    pub y: c_int,
    pub z: c_int,
    /// button state bits
    pub bstate: mmask_t,
}

const _: () = assert!(std::mem::size_of::<MEVENT>() == 20);

pub const NCURSES_ATTR_SHIFT: u32 = 8;

pub const KEY_CODE_YES: i32 = 0o400;
pub const KEY_MIN: i32 = 0o401;
pub const KEY_BREAK: i32 = 0o401;
pub const KEY_SRESET: i32 = 0o530;
pub const KEY_RESET: i32 = 0o531;
pub const KEY_DOWN: i32 = 0o402;
pub const KEY_UP: i32 = 0o403;
pub const KEY_LEFT: i32 = 0o404;
pub const KEY_RIGHT: i32 = 0o405;
pub const KEY_HOME: i32 = 0o406;
pub const KEY_BACKSPACE: i32 = 0o407;
pub const KEY_DL: i32 = 0o510;
pub const KEY_IL: i32 = 0o511;
pub const KEY_DC: i32 = 0o512;
pub const KEY_IC: i32 = 0o513;
pub const KEY_EIC: i32 = 0o514;
pub const KEY_CLEAR: i32 = 0o515;
pub const KEY_EOS: i32 = 0o516;
pub const KEY_EOL: i32 = 0o517;
pub const KEY_SF: i32 = 0o520;
pub const KEY_SR: i32 = 0o521;
pub const KEY_NPAGE: i32 = 0o522;
pub const KEY_PPAGE: i32 = 0o523;
pub const KEY_STAB: i32 = 0o524;
pub const KEY_CTAB: i32 = 0o525;
pub const KEY_CATAB: i32 = 0o526;
pub const KEY_ENTER: i32 = 0o527;
pub const KEY_PRINT: i32 = 0o532;
pub const KEY_LL: i32 = 0o533;
pub const KEY_A1: i32 = 0o534;
pub const KEY_A3: i32 = 0o535;
pub const KEY_B2: i32 = 0o536;
pub const KEY_C1: i32 = 0o537;
pub const KEY_C3: i32 = 0o540;
pub const KEY_BTAB: i32 = 0o541;
pub const KEY_BEG: i32 = 0o542;
pub const KEY_CANCEL: i32 = 0o543;
pub const KEY_CLOSE: i32 = 0o544;
pub const KEY_COMMAND: i32 = 0o545;
pub const KEY_COPY: i32 = 0o546;
pub const KEY_CREATE: i32 = 0o547;
pub const KEY_END: i32 = 0o550;
pub const KEY_EXIT: i32 = 0o551;
pub const KEY_FIND: i32 = 0o552;
pub const KEY_HELP: i32 = 0o553;
pub const KEY_MARK: i32 = 0o554;
pub const KEY_MESSAGE: i32 = 0o555;
pub const KEY_MOVE: i32 = 0o556;
pub const KEY_NEXT: i32 = 0o557;
pub const KEY_OPEN: i32 = 0o560;
pub const KEY_OPTIONS: i32 = 0o561;
pub const KEY_PREVIOUS: i32 = 0o562;
pub const KEY_REDO: i32 = 0o563;
pub const KEY_REFERENCE: i32 = 0o564;
pub const KEY_REFRESH: i32 = 0o565;
pub const KEY_REPLACE: i32 = 0o566;
pub const KEY_RESTART: i32 = 0o567;
pub const KEY_RESUME: i32 = 0o570;
pub const KEY_SAVE: i32 = 0o571;
pub const KEY_SBEG: i32 = 0o572;
pub const KEY_SCANCEL: i32 = 0o573;
pub const KEY_SCOMMAND: i32 = 0o574;
pub const KEY_SCOPY: i32 = 0o575;
pub const KEY_SCREATE: i32 = 0o576;
pub const KEY_SDC: i32 = 0o577;
pub const KEY_SDL: i32 = 0o600;
pub const KEY_SELECT: i32 = 0o601;
pub const KEY_SEND: i32 = 0o602;
pub const KEY_SEOL: i32 = 0o603;
pub const KEY_SEXIT: i32 = 0o604;
pub const KEY_SFIND: i32 = 0o605;
pub const KEY_SHELP: i32 = 0o606;
pub const KEY_SHOME: i32 = 0o607;
pub const KEY_SIC: i32 = 0o610;
pub const KEY_SLEFT: i32 = 0o611;
pub const KEY_SMESSAGE: i32 = 0o612;
pub const KEY_SMOVE: i32 = 0o613;
pub const KEY_SNEXT: i32 = 0o614;
pub const KEY_SOPTIONS: i32 = 0o615;
pub const KEY_SPREVIOUS: i32 = 0o616;
pub const KEY_SPRINT: i32 = 0o617;
pub const KEY_SREDO: i32 = 0o620;
pub const KEY_SREPLACE: i32 = 0o621;
pub const KEY_SRIGHT: i32 = 0o622;
pub const KEY_SRSUME: i32 = 0o623;
pub const KEY_SSAVE: i32 = 0o624;
pub const KEY_SSUSPEND: i32 = 0o625;
pub const KEY_SUNDO: i32 = 0o626;
pub const KEY_SUSPEND: i32 = 0o627;
pub const KEY_UNDO: i32 = 0o630;
pub const KEY_MOUSE: i32 = 0o631;
pub const KEY_RESIZE: i32 = 0o632;
pub const KEY_MAX: i32 = 0o777;
pub const A_NORMAL: attr_t = 0x0;
pub const A_ATTRIBUTES: attr_t = 0xffffff00;
pub const A_CHARTEXT: attr_t = 0xff;
pub const A_COLOR: attr_t = 0xff00;
pub const A_STANDOUT: attr_t = 0x10000;
pub const A_UNDERLINE: attr_t = 0x20000;
pub const A_REVERSE: attr_t = 0x40000;
pub const A_BLINK: attr_t = 0x80000;
pub const A_DIM: attr_t = 0x100000;
pub const A_BOLD: attr_t = 0x200000;
pub const A_ALTCHARSET: attr_t = 0x400000;
pub const A_INVIS: attr_t = 0x800000;
pub const A_PROTECT: attr_t = 0x1000000;
pub const A_HORIZONTAL: attr_t = 0x2000000;
pub const A_LEFT: attr_t = 0x4000000;
pub const A_LOW: attr_t = 0x8000000;
pub const A_RIGHT: attr_t = 0x10000000;
pub const A_TOP: attr_t = 0x20000000;
pub const A_VERTICAL: attr_t = 0x40000000;
pub const A_ITALIC: attr_t = 0x80000000;
pub const COLOR_BLACK: i32 = 0;
pub const COLOR_RED: i32 = 1;
pub const COLOR_GREEN: i32 = 2;
pub const COLOR_YELLOW: i32 = 3;
pub const COLOR_BLUE: i32 = 4;
pub const COLOR_MAGENTA: i32 = 5;
pub const COLOR_CYAN: i32 = 6;
pub const COLOR_WHITE: i32 = 7;
pub const ERR: i32 = -1;
pub const OK: i32 = 0;
pub const BUTTON1_RELEASED: mmask_t = 0x1;
pub const BUTTON1_PRESSED: mmask_t = 0x2;
pub const BUTTON1_CLICKED: mmask_t = 0x4;
pub const BUTTON1_DOUBLE_CLICKED: mmask_t = 0x8;
pub const BUTTON1_TRIPLE_CLICKED: mmask_t = 0x10;
pub const BUTTON2_RELEASED: mmask_t = 0x20;
pub const BUTTON2_PRESSED: mmask_t = 0x40;
pub const BUTTON2_CLICKED: mmask_t = 0x80;
pub const BUTTON2_DOUBLE_CLICKED: mmask_t = 0x100;
pub const BUTTON2_TRIPLE_CLICKED: mmask_t = 0x200;
pub const BUTTON3_RELEASED: mmask_t = 0x400;
pub const BUTTON3_PRESSED: mmask_t = 0x800;
pub const BUTTON3_CLICKED: mmask_t = 0x1000;
pub const BUTTON3_DOUBLE_CLICKED: mmask_t = 0x2000;
pub const BUTTON3_TRIPLE_CLICKED: mmask_t = 0x4000;
pub const BUTTON4_RELEASED: mmask_t = 0x8000;
pub const BUTTON4_PRESSED: mmask_t = 0x10000;
pub const BUTTON4_CLICKED: mmask_t = 0x20000;
pub const BUTTON4_DOUBLE_CLICKED: mmask_t = 0x40000;
pub const BUTTON4_TRIPLE_CLICKED: mmask_t = 0x80000;
pub const BUTTON5_RELEASED: mmask_t = 0x100000;
pub const BUTTON5_PRESSED: mmask_t = 0x200000;
pub const BUTTON5_CLICKED: mmask_t = 0x400000;
pub const BUTTON5_DOUBLE_CLICKED: mmask_t = 0x800000;
pub const BUTTON5_TRIPLE_CLICKED: mmask_t = 0x1000000;
pub const BUTTON_CTRL: mmask_t = 0x2000000;
pub const BUTTON_SHIFT: mmask_t = 0x4000000;
pub const BUTTON_ALT: mmask_t = 0x8000000;
pub const REPORT_MOUSE_POSITION: mmask_t = 0x10000000;
pub const ALL_MOUSE_EVENTS: mmask_t = 0xfffffff;

/// `KEY_F(n)`: value of function key n.
#[inline]
pub const fn KEY_F(n: i32) -> i32 {
    KEY_F0 + n
}
pub const KEY_F0: i32 = 0o410;

/// `COLOR_PAIR(n)`.
#[inline]
pub const fn COLOR_PAIR(n: i32) -> attr_t {
    ((n as chtype) << NCURSES_ATTR_SHIFT) & A_COLOR
}

/// `PAIR_NUMBER(a)`.
#[inline]
pub const fn PAIR_NUMBER(a: attr_t) -> i32 {
    ((a & A_COLOR) >> NCURSES_ATTR_SHIFT) as i32
}

/// `TERMTYPE` of `<term.h>` (ncurses 6, `NCURSES_XNAMES`): the first member of `TERMINAL`,
/// which is how the header's own `CUR` macro reads capabilities (`((TERMTYPE *)(cur_term))->`).
#[repr(C)]
pub struct TERMTYPE {
    pub term_names: *mut c_char,
    pub str_table: *mut c_char,
    pub Booleans: *mut c_char,
    pub Numbers: *mut c_short,
    pub Strings: *mut *mut c_char,
    pub ext_str_table: *mut c_char,
    pub ext_Names: *mut *mut c_char,
    pub num_Booleans: u16,
    pub num_Numbers: u16,
    pub num_Strings: u16,
    pub ext_Booleans: u16,
    pub ext_Numbers: u16,
    pub ext_Strings: u16,
}

/// `STRCOUNT` of `<term.h>`: the number of predefined string capabilities.
pub const STRCOUNT: i32 = 414;

/// One past the highest key code the terminal description can have put into the key
/// tries beyond `KEY_MAX`, or `None` when that cannot be told.
///
/// ncurses (`_nc_init_keytry`) gives the extended string capability with index `n`
/// (`STRCOUNT <= n < num_Strings`) the key code `n - STRCOUNT + KEY_MAX`; nothing else
/// creates codes above `KEY_MAX` unless the program calls `define_key()`.
pub fn extended_key_code_end() -> Option<i32> {
    // SAFETY: `cur_term` is null or points to the live TERMINAL set up by newterm()/initscr().
    unsafe {
        let term = ffi::cur_term;
        if term.is_null() {
            return None;
        }
        let total = (*term).num_Strings as i32;
        let extended = (*term).ext_Strings as i32;
        if total - extended != STRCOUNT || (*term).Strings.is_null() {
            return None;
        }
        Some(KEY_MAX + extended)
    }
}

mod ffi {
    use super::*;

    extern "C" {
        pub static mut COLORS: c_int;
        pub static mut COLOR_PAIRS: c_int;
        pub static mut ESCDELAY: c_int;

        pub fn waddnstr(win: *mut WINDOW, str: *const c_char, n: c_int) -> c_int;
        pub fn mvwaddnstr(win: *mut WINDOW, y: c_int, x: c_int, str: *const c_char, n: c_int) -> c_int;
        pub fn winnstr(win: *mut WINDOW, str: *mut c_char, n: c_int) -> c_int;
        pub fn mvwinnstr(win: *mut WINDOW, y: c_int, x: c_int, str: *mut c_char, n: c_int) -> c_int;
        pub fn newterm(type_: *const c_char, outfd: *mut FILE, infd: *mut FILE) -> *mut SCREEN;
        pub fn wchgat(win: *mut WINDOW, n: c_int, attr: attr_t, pair: c_short, opts: *const c_void) -> c_int;
        pub fn mvwchgat(win: *mut WINDOW, y: c_int, x: c_int, n: c_int, attr: attr_t, pair: c_short, opts: *const c_void) -> c_int;
        pub fn wtouchln(win: *mut WINDOW, y: c_int, n: c_int, changed: c_int) -> c_int;
        pub fn mousemask(newmask: mmask_t, oldmask: *mut mmask_t) -> mmask_t;
        pub fn getmouse(event: *mut MEVENT) -> c_int;
        pub fn keyname(c: c_int) -> *const c_char;
    }

    extern "C" {
        pub static mut stdscr: *mut WINDOW;
        pub static mut curscr: *mut WINDOW;
        pub static mut newscr: *mut WINDOW;
        pub static mut COLS: c_int;
        pub static mut LINES: c_int;
        pub static mut TABSIZE: c_int;
        pub static mut acs_map: [chtype; 128];
        pub static mut cur_term: *mut TERMTYPE;

        pub fn tigetstr(capname: *const c_char) -> *mut c_char;
        pub fn define_key(definition: *const c_char, keycode: c_int) -> c_int;
        pub fn key_defined(definition: *const c_char) -> c_int;
    }
}

/// Declares `extern "C"` functions together with safe `#[inline]` wrappers of the same name.
macro_rules! curses_fns {
    ($( $(#[$meta:meta])* fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)?; )*) => {
        mod raw {
            use super::*;
            extern "C" {
                $( pub fn $name($($arg: $ty),*) $(-> $ret)?; )*
            }
        }
        $(
            $(#[$meta])*
            #[inline]
            pub fn $name($($arg: $ty),*) $(-> $ret)? {
                unsafe { raw::$name($($arg),*) }
            }
        )*
    };
}

curses_fns! {
    /* Initialisation and terminal modes. */
    fn initscr() -> *mut WINDOW;
    fn endwin() -> c_int;
    fn isendwin() -> bool;
    fn nonl() -> c_int;
    fn nl() -> c_int;
    fn raw() -> c_int;
    fn noraw() -> c_int;
    fn cbreak() -> c_int;
    fn nocbreak() -> c_int;
    fn echo() -> c_int;
    fn noecho() -> c_int;
    fn curs_set(visibility: c_int) -> c_int;
    fn beep() -> c_int;
    fn flash() -> c_int;
    fn erasechar() -> c_char;
    fn killchar() -> c_char;
    fn napms(ms: c_int) -> c_int;
    fn set_tabsize(size: c_int) -> c_int;
    fn set_escdelay(ms: c_int) -> c_int;
    fn typeahead(fd: c_int) -> c_int;
    fn halfdelay(tenths: c_int) -> c_int;
    fn resizeterm(lines: c_int, columns: c_int) -> c_int;
    fn is_term_resized(lines: c_int, columns: c_int) -> bool;
    fn def_prog_mode() -> c_int;
    fn reset_prog_mode() -> c_int;
    fn def_shell_mode() -> c_int;
    fn reset_shell_mode() -> c_int;

    /* Colors. */
    fn has_colors() -> bool;
    fn can_change_color() -> bool;
    fn start_color() -> c_int;
    fn use_default_colors() -> c_int;
    fn assume_default_colors(fg: c_int, bg: c_int) -> c_int;
    fn init_pair(pair: c_short, fg: c_short, bg: c_short) -> c_int;
    fn init_color(color: c_short, r: c_short, g: c_short, b: c_short) -> c_int;

    /* Windows. */
    fn newwin(nlines: c_int, ncols: c_int, begin_y: c_int, begin_x: c_int) -> *mut WINDOW;
    fn delwin(win: *mut WINDOW) -> c_int;
    fn mvwin(win: *mut WINDOW, y: c_int, x: c_int) -> c_int;
    fn wresize(win: *mut WINDOW, lines: c_int, columns: c_int) -> c_int;
    fn getmaxy(win: *const WINDOW) -> c_int;
    fn getmaxx(win: *const WINDOW) -> c_int;
    fn getbegy(win: *const WINDOW) -> c_int;
    fn getbegx(win: *const WINDOW) -> c_int;
    fn getcury(win: *const WINDOW) -> c_int;
    fn getcurx(win: *const WINDOW) -> c_int;
    fn keypad(win: *mut WINDOW, bf: bool) -> c_int;
    fn nodelay(win: *mut WINDOW, bf: bool) -> c_int;
    fn leaveok(win: *mut WINDOW, bf: bool) -> c_int;
    fn scrollok(win: *mut WINDOW, bf: bool) -> c_int;
    fn clearok(win: *mut WINDOW, bf: bool) -> c_int;
    fn idlok(win: *mut WINDOW, bf: bool) -> c_int;
    fn intrflush(win: *mut WINDOW, bf: bool) -> c_int;
    fn meta(win: *mut WINDOW, bf: bool) -> c_int;
    fn wtimeout(win: *mut WINDOW, delay: c_int);
    fn touchwin(win: *mut WINDOW) -> c_int;
    fn redrawwin(win: *mut WINDOW) -> c_int;

    /* Output. */
    fn wmove(win: *mut WINDOW, y: c_int, x: c_int) -> c_int;
    fn waddch(win: *mut WINDOW, ch: chtype) -> c_int;
    fn mvwaddch(win: *mut WINDOW, y: c_int, x: c_int, ch: chtype) -> c_int;
    fn wbkgdset(win: *mut WINDOW, ch: chtype);
    fn wbkgd(win: *mut WINDOW, ch: chtype) -> c_int;
    fn werase(win: *mut WINDOW) -> c_int;
    fn wclear(win: *mut WINDOW) -> c_int;
    fn wclrtoeol(win: *mut WINDOW) -> c_int;
    fn wclrtobot(win: *mut WINDOW) -> c_int;
    fn wscrl(win: *mut WINDOW, n: c_int) -> c_int;
    fn wrefresh(win: *mut WINDOW) -> c_int;
    fn wnoutrefresh(win: *mut WINDOW) -> c_int;
    fn doupdate() -> c_int;
    fn whline(win: *mut WINDOW, ch: chtype, n: c_int) -> c_int;
    fn wvline(win: *mut WINDOW, ch: chtype, n: c_int) -> c_int;

    /* Input. */
    fn wgetch(win: *mut WINDOW) -> c_int;
    fn ungetch(ch: c_int) -> c_int;
    fn keyok(keycode: c_int, enable: bool) -> c_int;
    fn mouseinterval(erval: c_int) -> c_int;
    fn has_mouse() -> bool;
}

/* Attributes: the C prototypes take `int`; `attr_t` values are passed as-is. */

mod raw_attr {
    use super::*;
    extern "C" {
        pub fn wattrset(win: *mut WINDOW, attrs: c_int) -> c_int;
        pub fn wattron(win: *mut WINDOW, attrs: c_int) -> c_int;
        pub fn wattroff(win: *mut WINDOW, attrs: c_int) -> c_int;
    }
}

/// `wattrset(win, attrs)`.
#[inline]
pub fn wattrset(win: *mut WINDOW, attrs: attr_t) -> i32 {
    unsafe { raw_attr::wattrset(win, attrs as c_int) }
}

/// `wattron(win, attrs)`.
#[inline]
pub fn wattron(win: *mut WINDOW, attrs: attr_t) -> i32 {
    unsafe { raw_attr::wattron(win, attrs as c_int) }
}

/// `wattroff(win, attrs)`.
#[inline]
pub fn wattroff(win: *mut WINDOW, attrs: attr_t) -> i32 {
    unsafe { raw_attr::wattroff(win, attrs as c_int) }
}

/* Variables (C globals / macros). */

#[inline]
pub fn stdscr() -> *mut WINDOW {
    unsafe { ffi::stdscr }
}
#[inline]
pub fn curscr() -> *mut WINDOW {
    unsafe { ffi::curscr }
}
#[inline]
pub fn newscr() -> *mut WINDOW {
    unsafe { ffi::newscr }
}
#[inline]
pub fn COLS() -> i32 {
    unsafe { ffi::COLS }
}
#[inline]
pub fn LINES() -> i32 {
    unsafe { ffi::LINES }
}
#[inline]
pub fn COLORS() -> i32 {
    unsafe { ffi::COLORS }
}
#[inline]
pub fn COLOR_PAIRS() -> i32 {
    unsafe { ffi::COLOR_PAIRS }
}
#[inline]
pub fn TABSIZE() -> i32 {
    unsafe { ffi::TABSIZE }
}
/// `TABSIZE = size` (pre-2008 ncurses way; tig uses `set_tabsize()`).
#[inline]
pub fn set_TABSIZE(size: i32) {
    unsafe { ffi::TABSIZE = size }
}
#[inline]
pub fn ESCDELAY() -> i32 {
    unsafe { ffi::ESCDELAY }
}

/// `refresh()`.
#[inline]
pub fn refresh() -> i32 {
    wrefresh(stdscr())
}

/// `clear()`.
#[inline]
pub fn clear() -> i32 {
    wclear(stdscr())
}

/// `getmaxyx(win, y, x)` -> `(y, x)`.
#[inline]
pub fn getmaxyx(win: *mut WINDOW) -> (i32, i32) {
    (getmaxy(win), getmaxx(win))
}

/// `getyx(win, y, x)` -> `(y, x)`.
#[inline]
pub fn getyx(win: *mut WINDOW) -> (i32, i32) {
    (getcury(win), getcurx(win))
}

/// `getbegyx(win, y, x)` -> `(y, x)`.
#[inline]
pub fn getbegyx(win: *mut WINDOW) -> (i32, i32) {
    (getbegy(win), getbegx(win))
}

/* Text output with explicit lengths. */

/// `waddnstr(win, str, n)`: add at most `n` bytes of `text` (`n < 0`: all of it).
/// Like C, output stops at a NUL byte inside `text`.
#[inline]
pub fn waddnstr(win: *mut WINDOW, text: &[u8], n: i32) -> i32 {
    let len = if n < 0 { text.len() } else { text.len().min(n as usize) };
    if len == 0 {
        return OK;
    }
    unsafe { ffi::waddnstr(win, text.as_ptr() as *const c_char, len as c_int) }
}

/// `waddstr(win, str)`.
#[inline]
pub fn waddstr(win: *mut WINDOW, text: &[u8]) -> i32 {
    waddnstr(win, text, -1)
}

/// `mvwaddnstr(win, y, x, str, n)`.
#[inline]
pub fn mvwaddnstr(win: *mut WINDOW, y: i32, x: i32, text: &[u8], n: i32) -> i32 {
    if wmove(win, y, x) == ERR {
        return ERR;
    }
    waddnstr(win, text, n)
}

/// `mvwaddstr(win, y, x, str)` (also the replacement for `mvwprintw`).
#[inline]
pub fn mvwaddstr(win: *mut WINDOW, y: i32, x: i32, text: &[u8]) -> i32 {
    mvwaddnstr(win, y, x, text, -1)
}

/// `winnstr(win, buf, n)`: read up to `n` bytes of window text at the cursor into `buf`
/// (overwritten; its length becomes the number of bytes read, i.e. C `strlen(buf)`).
pub fn winnstr(win: *mut WINDOW, buf: &mut Vec<u8>, n: i32) -> i32 {
    let n = n.max(0) as usize;
    buf.clear();
    buf.resize(n + 1, 0);
    let ret = unsafe { ffi::winnstr(win, buf.as_mut_ptr() as *mut c_char, n as c_int) };
    let len = if ret == ERR { 0 } else { buf.iter().position(|&c| c == 0).unwrap_or(n) };
    buf.truncate(len);
    ret
}

/// `mvwinnstr(win, y, x, buf, n)`; see [`winnstr`].
pub fn mvwinnstr(win: *mut WINDOW, y: i32, x: i32, buf: &mut Vec<u8>, n: i32) -> i32 {
    let n = n.max(0) as usize;
    buf.clear();
    buf.resize(n + 1, 0);
    let ret = unsafe { ffi::mvwinnstr(win, y, x, buf.as_mut_ptr() as *mut c_char, n as c_int) };
    let len = if ret == ERR { 0 } else { buf.iter().position(|&c| c == 0).unwrap_or(n) };
    buf.truncate(len);
    ret
}

/// `wchgat(win, n, attr, pair, NULL)`.
#[inline]
pub fn wchgat(win: *mut WINDOW, n: i32, attr: attr_t, pair: i32) -> i32 {
    unsafe { ffi::wchgat(win, n, attr, pair as c_short, std::ptr::null()) }
}

/// `touchline(win, start, count)`: mark whole lines as changed.
#[inline]
pub fn touchline(win: *mut WINDOW, start: i32, count: i32) -> i32 {
    unsafe { ffi::wtouchln(win, start, count, 1) }
}

/// `mvwchgat(win, y, x, n, attr, pair, NULL)`.
#[inline]
pub fn mvwchgat(win: *mut WINDOW, y: i32, x: i32, n: i32, attr: attr_t, pair: i32) -> i32 {
    unsafe { ffi::mvwchgat(win, y, x, n, attr, pair as c_short, std::ptr::null()) }
}

/// `newterm(NULL, outfd, infd)`: `type_` `None` means `$TERM`.
pub fn newterm(type_: Option<&std::ffi::CStr>, outfd: *mut FILE, infd: *mut FILE) -> *mut SCREEN {
    unsafe { ffi::newterm(type_.map_or(std::ptr::null(), |t| t.as_ptr()), outfd, infd) }
}

/// `mousemask(newmask, oldmask)`.
#[inline]
pub fn mousemask(newmask: mmask_t, oldmask: Option<&mut mmask_t>) -> mmask_t {
    unsafe { ffi::mousemask(newmask, oldmask.map_or(std::ptr::null_mut(), |m| m as *mut mmask_t)) }
}

/// `getmouse(&event)`.
#[inline]
pub fn getmouse(event: &mut MEVENT) -> i32 {
    unsafe { ffi::getmouse(event) }
}

/// `keyname(c)`: `None` when ncurses returns NULL.
pub fn keyname(c: i32) -> Option<&'static [u8]> {
    unsafe {
        let name = ffi::keyname(c);
        if name.is_null() {
            None
        } else {
            Some(std::ffi::CStr::from_ptr(name).to_bytes())
        }
    }
}

/// `tigetstr(capname)`: `None` for absent/cancelled capabilities (`NULL` or `(char *) -1`).
pub fn tigetstr(capname: &std::ffi::CStr) -> Option<&'static [u8]> {
    unsafe {
        let value = ffi::tigetstr(capname.as_ptr());
        if value.is_null() || value as isize == -1 {
            None
        } else {
            Some(std::ffi::CStr::from_ptr(value).to_bytes())
        }
    }
}

/// `define_key(definition, keycode)`; `definition` `None` removes the binding of `keycode`.
pub fn define_key(definition: Option<&std::ffi::CStr>, keycode: i32) -> i32 {
    unsafe { ffi::define_key(definition.map_or(std::ptr::null(), |d| d.as_ptr()), keycode) }
}

/// `key_defined(definition)`.
pub fn key_defined(definition: &std::ffi::CStr) -> i32 {
    unsafe { ffi::key_defined(definition.as_ptr()) }
}

/* Line graphics: `ACS_*` are `acs_map[c]` lookups, valid after `initscr()`/`newterm()`. */

#[inline]
pub fn NCURSES_ACS(c: u8) -> chtype {
    unsafe { (*std::ptr::addr_of!(ffi::acs_map))[c as usize] }
}

macro_rules! acs {
    ($($name:ident = $c:literal;)*) => {
        $( #[inline] pub fn $name() -> chtype { NCURSES_ACS($c) } )*
    };
}

acs! {
    ACS_ULCORNER = b'l';
    ACS_LLCORNER = b'm';
    ACS_URCORNER = b'k';
    ACS_LRCORNER = b'j';
    ACS_LTEE = b't';
    ACS_RTEE = b'u';
    ACS_BTEE = b'v';
    ACS_TTEE = b'w';
    ACS_HLINE = b'q';
    ACS_VLINE = b'x';
    ACS_PLUS = b'n';
    ACS_S1 = b'o';
    ACS_S9 = b's';
    ACS_DIAMOND = b'`';
    ACS_CKBOARD = b'a';
    ACS_DEGREE = b'f';
    ACS_PLMINUS = b'g';
    ACS_BULLET = b'~';
    ACS_LARROW = b',';
    ACS_RARROW = b'+';
    ACS_DARROW = b'.';
    ACS_UARROW = b'-';
    ACS_BOARD = b'h';
    ACS_LANTERN = b'i';
    ACS_BLOCK = b'0';
}
