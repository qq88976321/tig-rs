//! display.c / display.h — the curses screen, the two view slots, status line and input.

use crate::curses::{self, WINDOW};
use crate::keys::Key;
use crate::types::VerticalSplit;
use crate::util::{Global, StatusCode};
use crate::view::V;

/// C `get_input(prompt_position, key)`: wait for one key press, updating views and handling
/// resizes meanwhile.  Returns the key value, or `OK` for a multibyte key.
pub fn get_input(prompt_position: i32, key: &mut Key) -> i32 {
    todo!("get_input")
}

pub fn get_input_char() -> i32 {
    todo!("get_input_char")
}

/// `WINDOW *status_win`.
pub static STATUS_WIN: Global<*mut WINDOW> = Global::new(std::ptr::null_mut());

/// `status_win`.
#[inline]
pub fn status_win() -> *mut WINDOW {
    *STATUS_WIN.get()
}

/// C `update_status(msg, ...)` with the text already formatted (see `update_status!`).
pub fn update_status(msg: &[u8]) {
    todo!("update_status")
}

/// C `update_status_with_context(context, msg, ...)` with the text already formatted;
/// `context` `None` is C `NULL`.
pub fn update_status_with_context(context: Option<&[u8]>, msg: &[u8]) {
    todo!("update_status_with_context")
}

/// C `report(msg, ...)` with the text already formatted (see `report!`).
pub fn report(msg: &[u8]) {
    todo!("report")
}

pub fn report_clear() {
    todo!("report_clear")
}

/*
 * Display management.
 */

/// `struct view *display[2]`: the display array of active views.
pub static DISPLAY: Global<[Option<V>; 2]> = Global::new([None, None]);

/// `unsigned int current_view`: the index of the current view in `display`.
pub static CURRENT_VIEW: Global<usize> = Global::new(0);

/// `display` (C global array): `display()[0]`, `display()[current_view()]`.
#[inline]
pub fn display() -> &'static mut [Option<V>; 2] {
    DISPLAY.get()
}

/// `current_view` (read); assign with `*CURRENT_VIEW.get() = i` / [`set_current_view`].
#[inline]
pub fn current_view() -> usize {
    *CURRENT_VIEW.get()
}

#[inline]
pub fn set_current_view(index: usize) {
    *CURRENT_VIEW.get() = index;
}

/// `foreach_displayed_view(view, i)`: `for (i, view) in foreach_displayed_view() { ... }`.
/// Like the C macro it stops at the first empty slot.
pub fn foreach_displayed_view() -> impl Iterator<Item = (usize, V)> {
    let display = *display();
    display.into_iter().map_while(|view| view).enumerate()
}

/// `displayed_views()`.
#[inline]
pub fn displayed_views() -> usize {
    let display = display();
    display[0].is_some() as usize + display[1].is_some() as usize
}

/// `view_is_displayed(view)`.
#[inline]
pub fn view_is_displayed(view: V) -> bool {
    let display = display();
    display[0] == Some(view) || display[1] == Some(view)
}

pub fn init_tty() {
    todo!("init_tty")
}

pub fn init_display() {
    todo!("init_display")
}

pub fn resize_display() {
    todo!("resize_display")
}

pub fn redraw_display(clear: bool) {
    todo!("redraw_display")
}

pub fn save_display(path: &[u8]) -> bool {
    todo!("save_display")
}

pub fn save_view(view: V, path: &[u8]) -> bool {
    todo!("save_view")
}

pub fn vertical_split_is_enabled(vsplit: VerticalSplit, height: i32, width: i32) -> bool {
    todo!("vertical_split_is_enabled")
}

pub fn apply_vertical_split(base_width: i32) -> i32 {
    todo!("apply_vertical_split")
}

/// C `open_external_viewer(argv, dir, silent, confirm, echo, quick, refresh, notice)`.
#[allow(clippy::too_many_arguments)]
pub fn open_external_viewer<S: AsRef<[u8]>>(
    argv: &[S],
    dir: Option<&[u8]>,
    silent: bool,
    confirm: bool,
    echo: bool,
    quick: bool,
    refresh: bool,
    notice: &[u8],
) -> bool {
    todo!("open_external_viewer")
}

pub fn open_editor(file: &[u8], lineno: u32) {
    todo!("open_editor")
}

pub fn enable_mouse(enable: bool) {
    todo!("enable_mouse")
}

pub fn open_script(path: &[u8]) -> StatusCode {
    todo!("open_script")
}

pub fn is_script_executing() -> bool {
    todo!("is_script_executing")
}

/// `get_cursor_pos(cursor_y, cursor_x)` -> `(y, x)`.
#[inline]
pub fn get_cursor_pos() -> (i32, i32) {
    curses::getyx(curses::newscr())
}

/// `set_cursor_pos(cursor_y, cursor_x)`.
#[inline]
pub fn set_cursor_pos(cursor_y: i32, cursor_x: i32) -> i32 {
    curses::wmove(curses::newscr(), cursor_y, cursor_x)
}
