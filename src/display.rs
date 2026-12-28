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

//! display.c / display.h — the curses screen, the two view slots, status line and input.

use std::io::Write;
use std::os::unix::ffi::OsStrExt;

use crate::curses::{self, *};
use crate::draw::redraw_view;
use crate::io::{io_done, io_exec, io_get, io_read_buf, io_run_bg, io_run_fg, path_expand, Io, IO_RD, IO_RD_WITH_STDERR};
use crate::keys::{get_key_value, Key};
use crate::line::{get_line_attr, get_line_type_name, init_colors, LINE_STATUS, LINE_TITLE_BLUR};
use crate::options::{opt, opt_editor};
use crate::refdb::load_refs;
use crate::repo::repo;
use crate::string::{cstr, format_buffer, getenv, string_trim_end, utf8_char_length, BString};
use crate::tig::{key_ctl, KEY_ESC, KEY_RETURN, KEY_TAB, MIN_VIEW_HEIGHT, MIN_VIEW_WIDTH, SIZEOF_STR, VSPLIT_SCALE};
use crate::types::{enum_name, Graphic, RefreshMode, VerticalSplit};
use crate::util::{apply_step, eputs, get_status_message, Global, StatusCode, DIE_CALLBACK, SUCCESS};
use crate::view::{foreach_view, refresh_view, update_view, update_view_title, view_can_refresh, ViewColumnData, V};
use crate::watch::{watch_dirty, watch_periodic, watch_update, WATCH_EVENT_AFTER_COMMAND};

const MAX_KEYS: i32 = 2000;

/// `struct view *display[2]`: the display array of active views.
pub static DISPLAY: Global<[Option<V>; 2]> = Global::new([None, None]);

/// `unsigned int current_view`: the index of the current view in `display`.
pub static CURRENT_VIEW: Global<usize> = Global::new(0);
/// C `current_view_focused_by_user` (PR #1477): true when the user moved focus with
/// view-next (Tab).  Next/previous then act on the focused view instead of the parent view.
pub static CURRENT_VIEW_FOCUSED_BY_USER: Global<bool> = Global::new(false);

/// `static WINDOW *display_win[2]`.
static DISPLAY_WIN: Global<[*mut WINDOW; 2]> = Global::new([std::ptr::null_mut(); 2]);
/// `static WINDOW *display_title[2]`.
static DISPLAY_TITLE: Global<[*mut WINDOW; 2]> = Global::new([std::ptr::null_mut(); 2]);
/// `static WINDOW *display_sep`.
static DISPLAY_SEP: Global<*mut WINDOW> = Global::new(std::ptr::null_mut());

/// `struct display_tty`.
struct DisplayTty {
    file: *mut libc::FILE,
    fd: i32,
    attr: Option<Box<libc::termios>>,
    opgrp: libc::pid_t,
}

/// `static struct display_tty opt_tty = { NULL, -1, NULL, -1 }`.
static OPT_TTY: Global<DisplayTty> = Global::new(DisplayTty { file: std::ptr::null_mut(), fd: -1, attr: None, opgrp: -1 });

/// `static struct io script_io = { -1 }`.
static SCRIPT_IO: Global<Io> = Global::new(Io::new());

pub fn is_script_executing() -> bool {
    SCRIPT_IO.get().pipe != -1
}

pub fn open_script(path: &[u8]) -> StatusCode {
    open_script_opt(Some(path))
}

/// C `open_script(path)` where `path` may be `NULL` (`:script` without an argument).
pub(crate) fn open_script_opt(path: Option<&[u8]>) -> StatusCode {
    if is_script_executing() {
        return error!("Scripts cannot be run from scripts");
    }

    let mut buf = BString::new();

    if !path_expand(&mut buf, SIZEOF_STR, path) {
        return error!("Failed to expand path: %s", path);
    }

    if io_open!(SCRIPT_IO.get(), "%s", buf) {
        SUCCESS
    } else {
        error!("Failed to open %s", buf)
    }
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
    let argv: Vec<&[u8]> = argv.iter().map(|arg| arg.as_ref()).collect();

    open_external_viewer_do(&argv, dir, silent, confirm, echo, quick, refresh, notice)
}

#[allow(clippy::too_many_arguments)]
fn open_external_viewer_do(argv: &[&[u8]], dir: Option<&[u8]>, silent: bool, confirm: bool, echo: bool, quick: bool, refresh: bool, notice: &[u8]) -> bool {
    let ok;

    if echo {
        let mut io = Io::new();
        let mut buf = BString::new();

        ok = io_exec(&mut io, IO_RD, dir, &[], argv, IO_RD_WITH_STDERR) && io_read_buf(&mut io, &mut buf, SIZEOF_STR, true);
        if !cstr(&buf).is_empty() {
            report!("%s", buf);
        }
    } else if silent || is_script_executing() {
        ok = io_run_bg(argv, dir);
    } else {
        let tty_fd = OPT_TTY.get().fd;
        let tty_file = OPT_TTY.get().file;

        unsafe {
            libc::signal(libc::SIGINT, libc::SIG_IGN);
        }
        curses::clear();
        curses::refresh();
        endwin(); /* restore original tty modes */
        restore_terminal_title();
        tty_restore_attr();
        ok = io_run_fg(argv, dir, tty_fd);
        if confirm || !ok {
            if !ok && !cstr(notice).is_empty() {
                eputs(cstr(notice));
            }

            if !ok || !quick {
                eputs(b"Press Enter to continue");
                unsafe {
                    libc::fgetc(tty_file);
                }
            }
        }
        unsafe {
            libc::fseek(tty_file, 0, libc::SEEK_END);
        }
        tty_restore_attr();
        set_terminal_modes();
        unsafe {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
        }
    }

    if !watch_update(WATCH_EVENT_AFTER_COMMAND).is_empty() && refresh {
        let mut i = 0;
        while i < 2 {
            let Some(mut view) = display()[i] else { break };
            if watch_dirty(&mut view.watch) {
                refresh_view(view);
            }
            i += 1;
        }
    }
    redraw_display(true);
    ok
}

/// `tcsetattr(opt_tty.fd, TCSAFLUSH, opt_tty.attr)`.
fn tty_restore_attr() {
    let tty = OPT_TTY.get();
    let attr: *const libc::termios = match &tty.attr {
        Some(attr) => &**attr,
        None => std::ptr::null(),
    };
    unsafe {
        libc::tcsetattr(tty.fd, libc::TCSAFLUSH, attr);
    }
}

fn shell_escape(dst: &mut BString, dstlen: usize, src: &[u8]) {
    let mut pos = 0;

    dst.clear();
    dst.push(b'\''); /* opening quote */
    pos += 1;
    for &c in cstr(src) {
        if pos >= dstlen - 2 {
            break;
        }
        if c == b'\'' {
            if pos + 4 >= dstlen {
                break;
            }
            /* close current quote, insert escaped quote, reopen quote */
            dst.extend_from_slice(b"'\\''");
            pos += 4;
        } else {
            dst.push(c);
            pos += 1;
        }
    }
    dst.push(b'\''); /* closing quote */
}

const EDITOR_LINENO_MSG: &str = "*** Your editor reported an error while opening the file.\n\
*** This is probably because it doesn't support the line\n\
*** number argument added automatically. The line number\n\
*** has been disabled for now. You can permanently disable\n\
*** it by adding the following line to ~/.tigrc\n\
***	set editor-line-number = no\n";

pub fn open_editor(file: &[u8], lineno: u32) {
    let mut escaped_file = BString::new();
    let mut editor_cmd = BString::new();

    let mut editor: Option<&[u8]> = getenv("TIG_EDITOR");
    if editor.is_none() {
        editor = getenv("GIT_EDITOR");
    }
    if editor.is_none() && !cstr(opt_editor()).is_empty() {
        editor = Some(cstr(opt_editor()));
    }
    if editor.is_none() {
        editor = getenv("VISUAL");
    }
    if editor.is_none() {
        editor = getenv("EDITOR");
    }
    let editor = editor.unwrap_or(b"vi");

    shell_escape(&mut escaped_file, SIZEOF_STR, file);

    if lineno != 0 && opt().editor_line_number {
        string_format!(editor_cmd, SIZEOF_STR, "%s +%u %s", editor, lineno, escaped_file);
    } else {
        string_format!(editor_cmd, SIZEOF_STR, "%s %s", editor, escaped_file);
    }

    let cdup = repo().cdup.clone();
    let editor_argv = argv!["sh", "-c", &editor_cmd];

    if !open_external_viewer(&editor_argv, Some(&cdup), false, false, false, false, true, EDITOR_LINENO_MSG.as_bytes()) {
        opt().editor_line_number = false;
    }
}

fn apply_horizontal_split(mut base: V, mut view: V) {
    view.width = base.width;
    view.height = apply_step(opt().split_view_height, base.height);
    view.height = view.height.max(MIN_VIEW_HEIGHT);
    view.height = view.height.min(base.height - MIN_VIEW_HEIGHT);
    base.height -= view.height;
}

#[inline(never)]
pub fn apply_vertical_split(base_width: i32) -> i32 {
    let mut width = apply_step(opt().split_view_width, base_width);

    width = width.max(MIN_VIEW_WIDTH);
    width = width.min(base_width - MIN_VIEW_WIDTH);

    width
}

pub fn vertical_split_is_enabled(vsplit: VerticalSplit, height: i32, width: i32) -> bool {
    if vsplit == VerticalSplit::AUTO {
        return width > 160 || width as f64 * VSPLIT_SCALE > ((height - 1) * 2) as f64;
    }
    vsplit == VerticalSplit::VERTICAL
}

fn redraw_display_separator(clear: bool) {
    let display_sep = *DISPLAY_SEP.get();

    if !display_sep.is_null() {
        let mut lineno = 0;

        if clear {
            wclear(display_sep);
        }
        wbkgdset(display_sep, get_line_attr(None, LINE_TITLE_BLUR));

        match opt().line_graphics {
            Graphic::ASCII => loop {
                let ret = mvwaddch(display_sep, lineno, 0, b'|' as chtype);
                lineno += 1;
                if ret != OK {
                    break;
                }
            },
            Graphic::DEFAULT => loop {
                let ret = mvwaddch(display_sep, lineno, 0, ACS_VLINE());
                lineno += 1;
                if ret != OK {
                    break;
                }
            },
            Graphic::UTF_8 => loop {
                let ret = mvwaddstr(display_sep, lineno, 0, "│".as_bytes());
                lineno += 1;
                if ret != OK {
                    break;
                }
            },
        }

        wnoutrefresh(display_sep);
    }
}

fn create_or_move_display_separator(height: i32, x: i32) {
    let display_sep = DISPLAY_SEP.get();

    if display_sep.is_null() {
        *display_sep = newwin(height, 1, 0, x);
        if display_sep.is_null() {
            die!("Failed to create separator window");
        }
    } else {
        wresize(*display_sep, height, 1);
        mvwin(*display_sep, 0, x);
    }
}

fn remove_display_separator() {
    let display_sep = DISPLAY_SEP.get();

    if !display_sep.is_null() {
        delwin(*display_sep);
        *display_sep = std::ptr::null_mut();
    }
}

pub fn resize_display() {
    let mut base = display()[0].expect("resize_display: no view displayed");
    let mut view = display()[1].unwrap_or(base);

    /* Setup window dimensions */

    let (height, width) = getmaxyx(stdscr());

    /* Make room for the status window. */
    base.height = height - 1;
    base.width = width;

    let vsplit = vertical_split_is_enabled(opt().vertical_split, height, width);

    if view != base {
        if vsplit {
            view.height = base.height;
            view.width = apply_vertical_split(base.width);
            base.width -= view.width;

            /* Make room for the separator bar. */
            view.width -= 1;

            create_or_move_display_separator(base.height, base.width);
            redraw_display_separator(false);
        } else {
            remove_display_separator();
            apply_horizontal_split(base, view);
        }

        /* Make room for the title bar. */
        view.height -= 1;
    } else {
        remove_display_separator();
    }

    /* Make room for the title bar. */
    base.height -= 1;

    let mut x = 0;
    let mut y = 0;

    let mut i = 0;
    while i < 2 {
        let Some(mut view) = display()[i] else { break };
        let display_win = DISPLAY_WIN.get();
        let display_title = DISPLAY_TITLE.get();

        if display_win[i].is_null() {
            display_win[i] = newwin(view.height, view.width, y, x);
            if display_win[i].is_null() {
                die!("Failed to create %s view", view.name);
            }

            scrollok(display_win[i], false);

            display_title[i] = newwin(1, view.width, y + view.height, x);
            if display_title[i].is_null() {
                die!("Failed to create title window");
            }
        } else {
            wresize(display_win[i], view.height, view.width);
            mvwin(display_win[i], y, x);
            wresize(display_title[i], 1, view.width);
            mvwin(display_title[i], y + view.height, x);
        }

        view.win = display_win[i];
        view.title = display_title[i];

        if vsplit {
            x += view.width + 1;
        } else {
            y += view.height + 1;
        }
        i += 1;
    }

    redraw_display_separator(false);
}

pub fn redraw_display(clear: bool) {
    let mut i = 0;
    while i < 2 {
        let Some(view) = display()[i] else { break };
        if clear {
            wclear(view.win);
        }
        redraw_view(view);
        update_view_title(view);
        i += 1;
    }

    redraw_display_separator(clear);
}

/// `fprintf(file, "%s\n", out) == strlen(out) + 1`.
fn save_line(file: &mut dyn Write, out: &[u8]) -> bool {
    file.write_all(out).is_ok() && file.write_all(b"\n").is_ok()
}

fn save_window_line(file: &mut dyn Write, win: *mut WINDOW, y: i32, buf: &mut Vec<u8>, bufsize: usize) -> bool {
    let read = mvwinnstr(win, y, 0, buf, bufsize as i32);

    if read == ERR {
        return false;
    }
    save_line(file, string_trim_end(buf))
}

fn save_window_vline(file: &mut dyn Write, left: *mut WINDOW, right: *mut WINDOW, y: i32, buf: &mut Vec<u8>, buf2: &mut Vec<u8>, bufsize: usize) -> bool {
    let read1 = mvwinnstr(left, y, 0, buf, bufsize as i32);
    let read2 = if read1 == ERR { ERR } else { mvwinnstr(right, y, 0, buf2, bufsize as i32 - read1 - 1) };

    if read2 == ERR {
        return false;
    }
    /* C: the right text is read to `buf + read1 + 1` and `buf[read1] = '|'`. */
    if (read1 as usize) <= buf.len() {
        buf.truncate(read1 as usize);
        buf.push(b'|');
        buf.extend_from_slice(buf2);
    }

    save_line(file, string_trim_end(buf))
}

/// `fopen(path, "w")`.
fn fopen_w(path: &[u8]) -> Option<std::io::BufWriter<std::fs::File>> {
    let path = std::ffi::OsStr::from_bytes(cstr(path));
    std::fs::File::create(path).ok().map(std::io::BufWriter::new)
}

pub fn save_display(path: &[u8]) -> bool {
    let Some(mut file) = fopen_w(path) else { return false };
    let mut ok = true;
    let view = display()[0].expect("save_display: no view displayed");

    let (_, width) = getmaxyx(stdscr());
    let linelen = (width * 4).max(0) as usize;
    let mut line: Vec<u8> = Vec::with_capacity(linelen + 1);

    if view.width < width && display()[1].is_some() {
        let left = display()[0].unwrap();
        let right = display()[1].unwrap();
        let mut line2: Vec<u8> = Vec::with_capacity(linelen + 1);

        let mut i = 0;
        while ok && i < left.height {
            ok = save_window_vline(&mut file, left.win, right.win, i, &mut line, &mut line2, linelen);
            i += 1;
        }
        if ok {
            ok = save_window_vline(&mut file, left.title, right.title, 0, &mut line, &mut line2, linelen);
        }
    } else {
        let mut j = 0;
        while j < 2 {
            let Some(view) = display()[j] else { break };
            let mut i = 0;
            while ok && i < view.height {
                ok = save_window_line(&mut file, view.win, i, &mut line, linelen);
                i += 1;
            }
            if ok {
                ok = save_window_line(&mut file, view.title, 0, &mut line, linelen);
            }
            j += 1;
        }
    }

    if file.flush().is_err() {
        ok = false;
    }
    ok
}

/*
 * Dump view data to file.
 *
 * FIXME: Add support for more line state and column data.
 */
pub fn save_view(view: V, path: &[u8]) -> bool {
    let mut column_data = ViewColumnData::new();
    let Some(mut file) = fopen_w(path) else { return false };
    let mut out = BString::new();

    bwrite!(out, "View: %s\n", view.name);
    if let Some(prev) = view.prev {
        if prev != view {
            bwrite!(out, "Prev: %s\n", prev.name);
        }
    }
    if let Some(parent) = view.parent {
        bwrite!(out, "Parent: %s\n", parent.name);
    }
    bwrite!(out, "Ref: %s\n", view.ref_);
    bwrite!(out, "Dimensions: height=%d width=%d\n", view.height, view.width);
    bwrite!(out, "Position: offset=%lu column=%lu lineno=%lu\n", view.pos.offset, view.pos.col, view.pos.lineno);
    let _ = file.write_all(&out);

    let mut i = 0;
    while i < view.lines() {
        let line = view.line[i];

        out.clear();
        bwrite!(out, "line[%3zu] type=%s selected=%u\n", i, enum_name(get_line_type_name(line.type_)), line.selected() as u32);

        if !view.columns.is_null() && view.ops.get_column_data.is_some_and(|get_column_data| get_column_data(view, i, &mut column_data)) {
            if let Some(box_) = column_data.box_ {
                let cells = box_.cells();
                let mut offset = 0usize;

                bwrite!(out, "line[%3zu] cells=%zu text=", i, cells.len());

                for cell in cells {
                    let text = box_.text.get(offset..).unwrap_or(b"");

                    bwrite!(out, "[%.*s]", cell.length as i32, text);
                    offset += cell.length as usize;
                }

                out.push(b'\n');
            }
        }
        let _ = file.write_all(&out);
        i += 1;
    }

    let _ = file.flush();
    true
}

/*
 * Status management
 */

/// Whether or not the curses interface has been initialized.
static CURSED: Global<bool> = Global::new(false);

/// `WINDOW *status_win`: the status window is used for polling keystrokes.
pub static STATUS_WIN: Global<*mut WINDOW> = Global::new(std::ptr::null_mut());

/// `status_win`.
#[inline]
pub fn status_win() -> *mut WINDOW {
    *STATUS_WIN.get()
}

/// Reading from the prompt?
static INPUT_MODE: Global<bool> = Global::new(false);

static STATUS_EMPTY: Global<bool> = Global::new(false);

/// Update status and title window.
///
/// C tests `*msg` on the *format string*; no caller in tig passes an empty format (messages
/// are cleared with `report_clear()`), so the message always counts as non-empty here even
/// when its expansion is empty (`report("%s", "")` clears the line and leaves
/// `status_empty` false, exactly like C).
fn update_status_window(context: Option<&[u8]>, msg: &[u8]) -> bool {
    if *INPUT_MODE.get() {
        return false;
    }

    let status_win = status_win();

    wmove(status_win, 0, 0);
    waddstr(status_win, msg);
    *STATUS_EMPTY.get() = false;
    wclrtoeol(status_win);

    if let Some(context) = context {
        let context = cstr(context);

        if !context.is_empty() {
            let contextlen = context.len();
            let (y, x) = getyx(status_win);
            let (_, width) = getmaxyx(status_win);

            /* C compares `size_t contextlen < width - x` (the int is converted). */
            if (contextlen as u64) < ((width - x) as i64 as u64) {
                mvwaddstr(status_win, 0, (width as i64 - contextlen as i64) as i32, context);
                wmove(status_win, y, x);
            }
        }
    }

    true
}

/// C `update_status(msg, ...)` with the text already formatted (see `update_status!`).
pub fn update_status(msg: &[u8]) {
    update_status_window(Some(b""), msg);
}

/// C `update_status_with_context(context, msg, ...)` with the text already formatted;
/// `context` `None` is C `NULL`.
pub fn update_status_with_context(context: Option<&[u8]>, msg: &[u8]) {
    update_status_window(context, msg);
}

/// The out-of-line body of [`report!`]: format, then [`report`].
#[inline(never)]
pub fn report_format(fmt: &[u8], args: &[crate::string::Arg<'_>]) {
    let mut msg = Vec::new();

    crate::string::bprintf(&mut msg, fmt, args);
    report(&msg)
}

/// C `report(msg, ...)` with the text already formatted (see `report!`).
pub fn report(msg: &[u8]) {
    let Some(view) = display()[current_view()] else {
        let mut buf = msg.to_vec();

        format_buffer(&mut buf, SIZEOF_STR, true);
        die!("%s", buf);
    };

    if update_status_window(Some(b""), msg) {
        wnoutrefresh(status_win());
    }

    update_view_title(view);
}

pub fn report_clear() {
    let Some(view) = display()[current_view()] else { return };

    if !*INPUT_MODE.get() && !*STATUS_EMPTY.get() {
        werase(status_win());
        doupdate();
    }
    *STATUS_EMPTY.get() = true;
    update_view_title(view);
}

fn done_display() {
    if *CURSED.get() {
        if !status_win().is_null() {
            werase(status_win());
            doupdate();
        }
        curs_set(1);
        endwin();
        restore_terminal_title();
    }
    *CURSED.get() = false;

    if OPT_TTY.get().attr.is_some() {
        tty_restore_attr();
        OPT_TTY.get().attr = None;
    }

    let tty = OPT_TTY.get();

    if tty.opgrp != -1 {
        unsafe {
            libc::signal(libc::SIGTTOU, libc::SIG_IGN);
            libc::tcsetpgrp(tty.fd, tty.opgrp);
            libc::signal(libc::SIGTTOU, libc::SIG_DFL);
        }
    }
}

/// `done_display` as an `atexit(3)` handler.
extern "C" fn done_display_atexit() {
    done_display();
}

fn set_terminal_modes() {
    nonl(); /* Disable conversion and detect newlines from input. */
    raw(); /* Take input chars one at a time, no wait for \n */
    noecho(); /* Don't echo input */
    curs_set(0);
    leaveok(stdscr(), false);
}

/*
 * Terminal window title (PR #1431).
 *
 * Differences from the upstream patch: it is only done when the `terminal-title` option is
 * set; the escape sequences are only written when the title changes, not on every title
 * bar update; nothing is written under TIG_NO_DISPLAY; the previous title is saved when
 * the first title is set (instead of in init_display()) and also restored while an
 * external command owns the terminal; control characters in the repository name are
 * replaced so that it cannot smuggle escape sequences to the terminal.
 */

struct TerminalTitle {
    /// The title pushed on the terminal's title stack is ours to restore.
    saved: bool,
    /// View name of the title that is currently set.
    view_name: &'static str,
    /// C `get_repo_name()`'s static buffer.
    repo_name: Option<BString>,
}

static TERMINAL_TITLE: Global<TerminalTitle> = Global::new(TerminalTitle { saved: false, view_name: "", repo_name: None });

fn write_tty(bytes: &[u8]) {
    let fd = OPT_TTY.get().fd;

    if fd >= 0 {
        unsafe {
            libc::write(fd, bytes.as_ptr().cast(), bytes.len());
        }
    }
}

/// C `get_repo_name()` (src/view.c in the patch) on an explicit git directory: the name of
/// the directory that holds `.git`, else the name of the git directory itself.
fn repo_name_from_git_dir(git_dir: &[u8]) -> BString {
    let git_dir = cstr(git_dir);
    let resolved = if git_dir.is_empty() { None } else { std::fs::canonicalize(std::ffi::OsStr::from_bytes(git_dir)).ok() };
    let Some(resolved) = resolved else {
        return b"unknown".to_vec();
    };

    /* basename("/") is "/". */
    let base_of = |path: &std::path::Path| path.file_name().map_or(b"/".to_vec(), |name| name.as_bytes().to_vec());
    let mut name = base_of(&resolved);

    if name == b".git" {
        name = resolved.parent().map_or(b"/".to_vec(), base_of);
    }
    name.truncate(crate::tig::SIZEOF_REF - 1);
    for c in name.iter_mut() {
        if *c < 0x20 || *c == 0x7f {
            *c = b'?';
        }
    }
    name
}

/// C `set_terminal_title(title)`.
fn set_terminal_title(title: &[u8]) {
    let mut buf = BString::with_capacity(title.len() + 5);

    buf.extend_from_slice(b"\x1b]0;");
    buf.extend_from_slice(title);
    buf.push(0x07);
    if buf.len() < SIZEOF_STR {
        write_tty(&buf);
    }
}

/// C `save_terminal_title()`.
fn save_terminal_title() {
    write_tty(b"\x1b[22;2t");
}

/// C `restore_terminal_title()`; does nothing unless a title has been set.
fn restore_terminal_title() {
    let state = TERMINAL_TITLE.get();

    if state.saved {
        state.saved = false;
        state.view_name = "";
        write_tty(b"\x1b[23;2t");
    }
}

/// The part of the patch's `update_view_title()` that names the focused view in the
/// terminal title.  Called for every title bar update of the current view.
#[inline]
pub fn update_terminal_title(view_name: &'static str) {
    if !opt().terminal_title {
        if TERMINAL_TITLE.get().saved {
            restore_terminal_title();
        }
    } else if TERMINAL_TITLE.get().view_name != view_name {
        change_terminal_title(view_name);
    }
}

#[cold]
#[inline(never)]
fn change_terminal_title(view_name: &'static str) {
    if !*CURSED.get() || getenv("TIG_NO_DISPLAY").is_some() {
        return;
    }

    let state = TERMINAL_TITLE.get();

    if state.repo_name.is_none() {
        state.repo_name = Some(repo_name_from_git_dir(&repo().git_dir));
    }
    if !state.saved {
        save_terminal_title();
        state.saved = true;
    }
    state.view_name = view_name;

    let title = crate::bformat!("tig (%s): %s", state.repo_name.as_deref().unwrap_or(b"unknown"), view_name);
    set_terminal_title(&title);
}

pub fn init_tty() {
    let tty = OPT_TTY.get();

    /* open */
    tty.file = crate::platform::open_terminal();
    if tty.file.is_null() {
        die!("Failed to open tty for input");
    }
    tty.fd = unsafe { libc::fileno(tty.file) };

    /* attributes */
    let mut attr: Box<libc::termios> = Box::new(unsafe { std::mem::zeroed() });
    unsafe {
        libc::tcgetattr(tty.fd, &mut *attr);
    }
    tty.attr = Some(attr);

    if opt().pgrp {
        /* process-group leader */
        unsafe {
            libc::setpgid(libc::getpid(), libc::getpid());
            tty.opgrp = libc::tcgetpgrp(tty.fd);
            libc::signal(libc::SIGTTOU, libc::SIG_IGN);
            libc::tcsetpgrp(tty.fd, libc::getpid());
            libc::signal(libc::SIGTTOU, libc::SIG_DFL);
        }
    }

    *DIE_CALLBACK.get() = Some(done_display);
}

#[inline(never)]
pub fn init_display() {
    let no_display = getenv("TIG_NO_DISPLAY").is_some();
    let tty_file = OPT_TTY.get().file;

    if tty_file.is_null() {
        die!("Can't initialize display without tty");
    }

    if unsafe { libc::atexit(done_display_atexit) } != 0 {
        die!("Failed to register done_display");
    }

    /* Initialize the curses library */
    if !no_display && unsafe { libc::isatty(libc::STDIN_FILENO) } != 0 {
        /* Needed for ncurses 5.4 compatibility. */
        *CURSED.get() = !initscr().is_null();
    } else {
        /* Leave stdin and stdout alone when acting as a pager. */
        let out_tty = if no_display { unsafe { libc::fopen(c"/dev/null".as_ptr(), c"w+".as_ptr()) } } else { tty_file };

        if out_tty.is_null() {
            die!("Failed to open tty for output");
        }
        *CURSED.get() = !newterm(None, out_tty, tty_file).is_null();
    }

    if !*CURSED.get() {
        die!("Failed to initialize curses");
    }

    set_terminal_modes();
    init_colors();

    let (y, x) = getmaxyx(stdscr());
    *STATUS_WIN.get() = newwin(1, x, y - 1, 0);
    if status_win().is_null() {
        die!("Failed to create status window");
    }

    /* Enable keyboard mapping */
    keypad(status_win(), true);
    wbkgdset(status_win(), get_line_attr(None, LINE_STATUS));
    enable_mouse(opt().mouse);

    /* Disable extended keys so that esc-codes will be received
     * instead of extended key values (> KEY_MAX).
     * Then these keys can be mapped in .tigrc etc. */
    /* keyok() searches the whole key trie for every code (~7000 instructions each, 60 % of
     * a start-up for the full range).  Codes above KEY_MAX only exist for the extended
     * string capabilities of the terminal description, numbered consecutively from
     * KEY_MAX, and tig only calls define_key() with a code in prompts: for the rest of the range the
     * call cannot find anything, so it is skipped.  The full loop remains the fallback. */
    let end = extended_key_code_end().map_or(MAX_KEYS, |end| end.min(MAX_KEYS));
    for code in KEY_MAX..end {
        keyok(code, false);
    }

    set_tabsize(opt().tab_size);
}

/// The statics of C `read_script()`.
struct ScriptState {
    /// `input_buffer.data && *input_buffer.data == ':'`: the line being consumed is a
    /// prompt command, to be finished with a synthetic `<Enter>`.
    input_colon: bool,
    /// `line`: the text keys are parsed from (C: pointer into the io buffer or the literal
    /// `"<Enter>"`; here a copy, io lines die at the next `io_get`).
    line: BString,
    /// How much of `line` has been consumed.
    pos: usize,
}

static SCRIPT_STATE: Global<ScriptState> = Global::new(ScriptState { input_colon: false, line: Vec::new(), pos: 0 });

fn read_script(key: &mut Key) -> bool {
    let state = SCRIPT_STATE.get();

    while state.pos >= state.line.len() {
        if state.input_colon {
            state.line.clear();
            state.line.extend_from_slice(b"<Enter>");
            state.pos = 0;
            state.input_colon = false;
        } else {
            let script_io = SCRIPT_IO.get();

            match io_get(script_io, b'\n', true) {
                None => {
                    io_done(script_io);
                    return false;
                }
                Some(data) => {
                    let data = cstr(data);
                    let skip = data.iter().take_while(|&&c| c == b' ' || c == b'\t').count();

                    state.input_colon = data.first() == Some(&b':');
                    if data.get(skip) == Some(&b'#') {
                        continue;
                    }
                    state.line.clear();
                    state.line.extend_from_slice(data);
                    state.pos = 0;
                }
            }
        }
    }

    let line = std::mem::take(&mut state.line);
    let mut rest: &[u8] = &line[state.pos..];
    let code = get_key_value(&mut rest, key);
    let pos = line.len() - rest.len().min(line.len());

    let state = SCRIPT_STATE.get();
    state.pos = pos;
    state.line = line;

    if code != SUCCESS {
        die!("Error reading script: %s", get_status_message(code));
    }
    true
}

/// The statics of C `get_input_char()`.
struct InputCharState {
    key: Key,
    bytes_pos: usize,
}

static INPUT_CHAR_STATE: Global<InputCharState> =
    Global::new(InputCharState { key: Key::from_value(0), bytes_pos: 0 });

pub fn get_input_char() -> i32 {
    if is_script_executing() {
        let state = INPUT_CHAR_STATE.get();

        if !state.key.modifiers.multibytes || state.bytes_pos >= state.key.bytes().len() {
            let mut key = Key::default();
            let ok = read_script(&mut key);

            let state = INPUT_CHAR_STATE.get();
            state.key = key;
            if !ok {
                return 0;
            }
            state.bytes_pos = 0;
        }

        let state = INPUT_CHAR_STATE.get();

        if !state.key.modifiers.multibytes {
            if state.key.value < 128 {
                return state.key.value;
            }
            die!("Only ASCII control characters can be used in prompts: %d", state.key.value);
        }

        let c = state.key.bytes[state.bytes_pos.min(6)];
        state.bytes_pos += 1;
        return c as i8 as i32;
    }

    unsafe { libc::fgetc(OPT_TTY.get().file) }
}

/// C `is_tty_gone()` (PR #1466): check whether the terminal has gone away, e.g. because the
/// terminal emulator was closed.  A revoked tty rejects terminal ioctls, which makes
/// `tcgetattr()` a cheap and portable way to detect this state.
#[cold]
fn is_tty_gone() -> bool {
    let mut attr = std::mem::MaybeUninit::<libc::termios>::uninit();

    if unsafe { libc::tcgetattr(OPT_TTY.get().fd, attr.as_mut_ptr()) } == 0 {
        return crate::platform::is_terminal_at_end(OPT_TTY.get().fd);
    }

    std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR)
}

fn update_views() -> bool {
    let mut is_loading = false;

    for view in foreach_view() {
        update_view(view);
        if view.pipe || (view_is_displayed(view) && !view.watch.changed.is_empty()) {
            is_loading = true;
        }
    }

    is_loading
}

/// Issue #335: the width of a diffstat is fixed when git is started (`--stat=<width>`, see
/// `view_exec()`), so reload the displayed views that show one (or may still read one)
/// when their width changed.
#[cold]
fn reload_resized_stat_views(old_widths: [Option<i32>; 2]) {
    for (i, old_width) in old_widths.into_iter().enumerate() {
        let Some(view) = display()[i] else { break };

        if old_width != Some(view.width)
            && crate::view::view_has_flags(view, crate::view::VIEW_FLEX_WIDTH)
            && (view.pipe
                || view.line.iter().any(|line| line.type_ == crate::line::LINE_DIFF_STAT)
                || crate::side_by_side::needs_other_layout(view, view.width))
        {
            crate::view::reload_view(view);
        }
    }
}

/// C `get_input(prompt_position, key)`: wait for one key press, updating views and handling
/// resizes meanwhile.  Returns the key value, or `OK` for a multibyte key.
pub fn get_input(prompt_position: i32, key: &mut Key) -> i32 {
    if prompt_position > 0 {
        *INPUT_MODE.get() = true;
    }

    *key = Key::default();

    loop {
        let mut delay = -1;

        if opt().refresh_mode != RefreshMode::MANUAL {
            let mut refs_refreshed = false;

            if opt().refresh_mode == RefreshMode::PERIODIC {
                delay = watch_periodic(opt().refresh_interval);
            }

            let mut i = 0;
            while i < 2 {
                let Some(mut view) = display()[i] else { break };
                if view_can_refresh(view) && watch_dirty(&mut view.watch) {
                    if !refs_refreshed {
                        load_refs(true);
                        refs_refreshed = true;
                    }
                    refresh_view(view);
                }
                i += 1;
            }
        }

        if update_views() {
            delay = 0;
        }

        /* Update the cursor position. */
        let (cursor_y, cursor_x);
        if prompt_position != 0 {
            (cursor_y, _) = getbegyx(status_win());
            cursor_x = prompt_position;
        } else {
            let view = display()[current_view()].expect("get_input: no current view");
            let (begy, begx) = getbegyx(view.win);

            cursor_x = begx + view.width - 1;
            cursor_y = (begy as usize).wrapping_add(view.pos.lineno.wrapping_sub(view.pos.offset)) as i32;
        }
        set_cursor_pos(cursor_y, cursor_x);

        let key_value;
        if is_script_executing() {
            /* Wait for the current command to complete. */
            if delay == 0 || !read_script(key) {
                continue;
            }
            return if key.modifiers.multibytes { OK } else { key.value };
        } else {
            /* Refresh, accept single keystroke of input */
            doupdate();
            wtimeout(status_win(), delay);
            key_value = wgetch(status_win());
        }

        /* wgetch() with nodelay() enabled returns ERR when
         * there's no input. */
        if key_value == ERR {
            /* PR #1466: wgetch() also returns ERR without waiting when the tty has been
             * hung up, which would turn this loop into a busy loop, so exit if no terminal
             * is left to read from.  (Not checked while polling with a zero delay: views
             * are loading then and the loop comes back here once they are done.) */
            if delay != 0 && is_tty_gone() {
                die!("Lost connection to the terminal");
            }
        } else if key_value == KEY_RESIZE {
            let (height, width) = getmaxyx(stdscr());
            let old_widths = [display()[0].map(|view| view.width), display()[1].map(|view| view.width)];

            wresize(status_win(), 1, width);
            mvwin(status_win(), height - 1, 0);
            wnoutrefresh(status_win());
            resize_display();
            redraw_display(true);
            reload_resized_stat_views(old_widths);
        } else if key_value == key_ctl(b'z' as i32) {
            unsafe {
                libc::raise(libc::SIGTSTP);
            }
        } else {
            let mut key_value = key_value;

            *INPUT_MODE.get() = false;
            if key_value == erasechar() as i32 {
                key_value = KEY_BACKSPACE;
            }

            /*
             * Ctrl-<key> values are represented using a 0x1F
             * bitmask on the key value. To 'unmap' we assume that:
             *
             * - Ctrl-Z is handled separately for job control.
             * - Ctrl-m is the same as Return/Enter.
             * - Ctrl-i is the same as Tab.
             * - Ctrl-[ is the same as Esc.
             *
             * For all other key values in the range the Ctrl flag
             * is set and the key value is updated to the proper
             * ASCII value.
             */
            if key_ctl(b'@' as i32) <= key_value
                && key_value <= key_ctl(b'_' as i32)
                && key_value != KEY_RETURN
                && key_value != KEY_TAB
                && key_value != KEY_ESC
            {
                key.modifiers.control = true;
                key_value |= 0x40;
            }

            /* Codes above KEY_MAX are those that a prompt defines while it is open. */
            if key_value >= KEY_MIN || key_value <= 0x1F {
                key.value = key_value;
                return key.value;
            }

            key.modifiers.multibytes = true;
            key.bytes[0] = key_value as u8;

            let key_length = utf8_char_length(&key.bytes) as usize;
            let mut pos = 1;
            while pos < key_length && pos < key.bytes.len() - 1 {
                key.bytes[pos] = wgetch(status_win()) as u8;
                pos += 1;
            }

            return OK;
        }
    }
}

pub fn enable_mouse(enable: bool) {
    static ENABLED: Global<bool> = Global::new(false);

    if enable != *ENABLED.get() {
        let mask: mmask_t = if enable { ALL_MOUSE_EVENTS } else { 0 };

        if mousemask(mask, None) != 0 {
            mouseinterval(0);
        }
        *ENABLED.get() = enable;
    }
}

/*
 * Display management.
 */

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

#[cfg(test)]
mod terminal_title_tests {
    use super::repo_name_from_git_dir;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn repo_name() {
        let root = std::env::temp_dir().join(format!("tig-title-test-{}", std::process::id()));
        let git_dir = root.join("my\x1b]0;repo").join(".git");
        let bare = root.join("bare.git");

        std::fs::create_dir_all(git_dir.join("worktrees").join("wt")).unwrap();
        std::fs::create_dir_all(&bare).unwrap();
        assert_eq!(repo_name_from_git_dir(git_dir.as_os_str().as_bytes()), b"my?]0;repo");
        assert_eq!(repo_name_from_git_dir(git_dir.join("worktrees/wt").as_os_str().as_bytes()), b"wt");
        assert_eq!(repo_name_from_git_dir(bare.as_os_str().as_bytes()), b"bare.git");
        assert_eq!(repo_name_from_git_dir(root.join("missing").as_os_str().as_bytes()), b"unknown");
        assert_eq!(repo_name_from_git_dir(b""), b"unknown");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
