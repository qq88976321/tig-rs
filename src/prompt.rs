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

//! prompt.c / prompt.h — status line prompts and the `:` command line.
//!
//! Only the non-readline code paths of prompt.c are ported (`HAVE_READLINE` is out of scope).
//! Lines are edited by [`LineEditor`] instead.

use std::ffi::CStr;

use crate::argv::{
    argv_copy, argv_flag_file_filter, argv_flag_preserve_empty, argv_flag_rev_filter, argv_format, argv_free, argv_from_string,
    argv_from_string_no_quotes, argv_to_string, argv_to_string_quoted, Argv,
};
use crate::curses::{
    curs_set, define_key, key_defined, wmove, COLS, KEY_BACKSPACE, KEY_DC, KEY_DOWN, KEY_END, KEY_ENTER, KEY_HOME, KEY_LEFT, KEY_RIGHT, KEY_UP, OK,
};
use crate::diff::{goto_file_line, shows_file_line_numbers};
use crate::display::{
    display, enable_mouse, get_input, is_script_executing, open_external_viewer, open_script_opt, redraw_display, report_clear,
    resize_display, save_display, save_view, status_win,
};
use crate::draw::redraw_view;
use crate::keys::{get_keybinding, key_to_control, key_to_unicode, key_to_value, parse_run_request_flags, Key, RunRequest, RunRequestFlags};
use crate::line::init_colors;
use crate::line_editor::{EditCommand, LineEditor};
use crate::options::{
    find_column_option_info, find_option_info, opt, option_info_table, parse_int, parse_step, save_options, set_option, OptionInfo,
    OptionValue, OPTION_INFO_SIZE,
};
use crate::pager::{open_pager_view, pager_view};
use crate::prompt_history::{add_to_history, HistoryKind, HistoryPosition};
use crate::repo::repo;
use crate::request::{get_request, Request, REQ_FIND_NEXT, REQ_FIND_PREV, REQ_NONE, REQ_QUIT, REQ_REFRESH, REQ_UNKNOWN};
use crate::string::{atoi, cstr, iscommit, strcmp, string_copy_rev, string_isnumber, string_ncopy, strstr, to_cstring, unicode_width, utf8_width, BString};
use crate::tig::{KEY_ESC, KEY_RETURN, SIZEOF_MED_STR, SIZEOF_REF, SIZEOF_STR};
use crate::types::{enum_equals_static, enum_name, enum_name_prefixed, find_enum_map};
use crate::util::{get_status_message, Global, StatusCode, ERROR_CUSTOM_MESSAGE, ERROR_OUT_OF_MEMORY, SUCCESS};
use crate::view::{
    foreach_view_column, get_sort_field, goto_id, reload_view, select_view_line, sort_view, view_can_refresh, view_column_name,
    view_has_flags, ViewFlag, OPEN_PREPARED, OPEN_WITH_STDERR, V, VIEW_FILE_FILTER, VIEW_NO_FLAGS, VIEW_RESET_DISPLAY,
    VIEW_REV_FILTER, VIEW_SORTABLE,
};
use crate::watch::watch_dirty;
use crate::wrap::{numbered_lines, view_line_of};

/// `enum input_status`.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputStatus {
    INPUT_OK,
    INPUT_SKIP,
    INPUT_DELETE,
    INPUT_STOP,
    INPUT_CANCEL,
}
pub use InputStatus::*;

/// `struct menu_item`.  Menus are slices (no `{ 0 }` terminator entry).
#[derive(Clone, Copy, Debug)]
pub struct MenuItem {
    pub hotkey: i32,
    pub text: &'static str,
    /// C `void *data`: only ever a string (the option name of the toggle menu).
    pub data: &'static str,
}

/// `input_handler`: called for every key press.  C passes state through `input->data`
/// (`void *`); here the handler is a closure that captures its state instead.
pub type InputHandler<'a> = &'a mut dyn FnMut(&mut Input, &Key) -> InputStatus;

/// `struct input` (without `handler` and `data`, see [`InputHandler`]).
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub allow_empty: bool,
    /// `char buf[SIZEOF_STR]`: the text typed so far (keep to `SIZEOF_STR - 1` bytes).
    pub buf: BString,
    /// `char context[SIZEOF_STR]`: text shown right aligned in the status line.
    pub context: BString,
}

/// `strlen(input->buf)`.  Also normalises the vector to its C-string contents so that the
/// vector length and the C string length agree.
fn input_buf_strlen(input: &mut Input) -> usize {
    let len = cstr(&input.buf).len();

    input.buf.truncate(len);
    len
}

/// C `prompt_input(prompt, input)`; the handler is passed separately (C: `input->handler`).
/// Returns false where C returns `NULL`; otherwise the result is `input.buf`.
///
/// `input.buf` emulates the C array: a store at an offset beyond the current string end
/// would be hidden behind the NUL terminator in C, so it is dropped here.
fn prompt_input(prompt: &[u8], input: &mut Input, handler: InputHandler<'_>) -> bool {
    let mut status = INPUT_OK;
    let mut chars_length = [0u8; SIZEOF_STR];
    let mut key = Key::default();
    let prompt = cstr(prompt);
    let promptlen = prompt.len() as i32;
    let mut pos: i32 = 0;
    let mut chars: i32 = 0;
    let mut last_buf_length: i32 = if promptlen != 0 { -1 } else { promptlen };

    input.buf.clear();
    input.context.clear();

    if promptlen > 0 {
        curs_set(1);
    }

    while status == INPUT_OK || status == INPUT_SKIP {
        let buf_length = input_buf_strlen(input) as i32 + promptlen;
        let offset = if pos != 0 || buf_length != last_buf_length { pos + promptlen } else { -1 };

        last_buf_length = buf_length;
        if offset >= 0 {
            update_status_with_context!(Some(&input.context[..]), "%s%.*s", prompt, pos, input.buf);
        } else {
            wmove(status_win(), 0, buf_length);
        }

        if get_input(offset, &mut key) == OK {
            let bytes = key.bytes();
            let len = bytes.len() as i32;

            if pos + len >= SIZEOF_STR as i32 {
                report!("Input string too long");
                curs_set(0);
                return false;
            }

            /* string_ncopy_do(input->buf + pos, sizeof(input->buf) - pos, key.data.bytes, len) */
            if pos >= 0 && pos as usize <= input.buf.len() {
                input.buf.truncate(pos as usize);
                input.buf.extend_from_slice(bytes);
            }
            pos += len;
            if (0..SIZEOF_STR as i32).contains(&chars) {
                chars_length[chars as usize] = len as u8;
            }
            chars += 1;
            status = handler(input, &key);
            if status != INPUT_OK {
                pos -= len;
                chars -= 1;
            } else {
                let changed_pos = input_buf_strlen(input) as i32;

                if changed_pos != pos {
                    pos = changed_pos;
                    /* C: chars_length[chars - 1] = changed_pos - (pos - len), with pos
                     * already updated. */
                    if (1..=SIZEOF_STR as i32).contains(&chars) {
                        chars_length[(chars - 1) as usize] = (changed_pos - (pos - len)) as u8;
                    }
                }
            }
        } else {
            status = handler(input, &key);
            if status == INPUT_DELETE {
                chars -= 1;
                let len = if (0..SIZEOF_STR as i32).contains(&chars) { chars_length[chars as usize] as i32 } else { 0 };

                pos -= len;
                status = INPUT_OK;
            } else {
                let changed_pos = input_buf_strlen(input) as i32;

                if changed_pos != pos {
                    pos = changed_pos;
                    /* C: chars_length[chars++] = changed_pos - pos, i.e. 0. */
                    if (0..SIZEOF_STR as i32).contains(&chars) {
                        chars_length[chars as usize] = 0;
                    }
                    chars += 1;
                }
            }
        }

        /* input->buf[pos] = 0 */
        if pos < 0 {
            pos = 0;
        }
        input_buf_strlen(input);
        if (pos as usize) < input.buf.len() {
            input.buf.truncate(pos as usize);
        }
    }

    curs_set(0);
    report_clear();

    if status == INPUT_CANCEL {
        return false;
    }

    /* input->buf[pos++] = 0 (already terminated at `pos` above) */
    true
}

pub fn prompt_default_handler(input: &mut Input, key: &Key) -> InputStatus {
    let value = key_to_value(key);

    if value == KEY_RETURN || value == KEY_ENTER || value == b'\n' as i32 {
        if !cstr(&input.buf).is_empty() || input.allow_empty {
            INPUT_STOP
        } else {
            INPUT_CANCEL
        }
    } else if value == KEY_BACKSPACE {
        if !cstr(&input.buf).is_empty() {
            INPUT_DELETE
        } else {
            INPUT_CANCEL
        }
    } else if value == KEY_ESC {
        INPUT_CANCEL
    } else {
        INPUT_SKIP
    }
}

fn prompt_script_handler(input: &mut Input, key: &Key) -> InputStatus {
    let value = key_to_value(key);

    if value == KEY_RETURN || value == KEY_ENTER || value == b'\n' as i32 {
        INPUT_STOP
    } else {
        INPUT_OK
    }
}

fn prompt_yesno_handler(input: &mut Input, key: &Key) -> InputStatus {
    let c = key_to_unicode(key);

    if c == b'y' as u64 || c == b'Y' as u64 {
        return INPUT_STOP;
    }
    if c == b'n' as u64 || c == b'N' as u64 || key_to_control(key) == b'C' {
        return INPUT_CANCEL;
    }
    prompt_default_handler(input, key)
}

pub fn prompt_yesno(prompt: &[u8]) -> bool {
    let mut prompt2 = BString::new();
    let mut input = Input { allow_empty: false, buf: BString::new(), context: BString::new() };

    if !string_format!(prompt2, SIZEOF_STR, "%s [Yy/Nn]", prompt) {
        return false;
    }

    prompt_input(&prompt2, &mut input, &mut prompt_yesno_handler)
}

/// C `read_prompt_handler()` + `struct incremental_input`: the handler of
/// [`read_prompt_incremental`].
fn read_prompt_handler(edit_mode: bool, handler: InputHandler<'_>, input: &mut Input, key: &Key) -> InputStatus {
    if edit_mode && !key.modifiers.multibytes {
        return prompt_default_handler(input, key);
    }

    if unicode_width(key_to_unicode(key), 8) == 0 {
        return INPUT_SKIP;
    }

    handler(input, key)
}

/// C `read_prompt_incremental(prompt, edit_mode, allow_empty, handler, data)`.  Returns the
/// input (C: pointer to the static input buffer), `None` when cancelled.
pub fn read_prompt_incremental(prompt: &[u8], edit_mode: bool, allow_empty: bool, handler: InputHandler<'_>) -> Option<BString> {
    let mut input = Input { allow_empty, buf: BString::new(), context: BString::new() };
    let mut incremental = |input: &mut Input, key: &Key| read_prompt_handler(edit_mode, handler, input, key);

    if prompt_input(prompt, &mut input, &mut incremental) {
        Some(input.buf)
    } else {
        None
    }
}

/// What a key does at a prompt (not in upstream, where it depends on readline).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptKey {
    Insert,
    Edit(EditCommand),
    OlderEntry,
    NewerEntry,
    Accept,
    Cancel,
    Ignore,
}

/// Values for keys that ncurses has no name for, above all that it uses itself.
const KEY_WORD_LEFT: i32 = 0x1000;
const KEY_WORD_RIGHT: i32 = 0x1001;
const KEY_KILL_WORD_LEFT: i32 = 0x1002;
const KEY_KILL_WORD_RIGHT: i32 = 0x1003;

/// What terminals send for them.  Without a definition the escape character would cancel the
/// prompt, and the rest be taken for keys of the view.
static EDITING_KEYS: [(&CStr, i32); 27] = [
    /* Ctrl and Alt with an arrow key: xterm and most others, then rxvt */
    (c"\x1b[1;5D", KEY_WORD_LEFT),
    (c"\x1b[1;5C", KEY_WORD_RIGHT),
    (c"\x1b[1;3D", KEY_WORD_LEFT),
    (c"\x1b[1;3C", KEY_WORD_RIGHT),
    (c"\x1b[5D", KEY_WORD_LEFT),
    (c"\x1b[5C", KEY_WORD_RIGHT),
    (c"\x1bOd", KEY_WORD_LEFT),
    (c"\x1bOc", KEY_WORD_RIGHT),
    /* Ctrl and Alt with Delete */
    (c"\x1b[3;5~", KEY_KILL_WORD_RIGHT),
    (c"\x1b[3;3~", KEY_KILL_WORD_RIGHT),
    /* All variants, as $TERM is not always right about them */
    (c"\x1b[H", KEY_HOME),
    (c"\x1bOH", KEY_HOME),
    (c"\x1b[1~", KEY_HOME),
    (c"\x1b[7~", KEY_HOME),
    (c"\x1b[F", KEY_END),
    (c"\x1bOF", KEY_END),
    (c"\x1b[4~", KEY_END),
    (c"\x1b[8~", KEY_END),
    (c"\x1b[3~", KEY_DC),
    /* Alt with a letter */
    (c"\x1bb", KEY_WORD_LEFT),
    (c"\x1bB", KEY_WORD_LEFT),
    (c"\x1bf", KEY_WORD_RIGHT),
    (c"\x1bF", KEY_WORD_RIGHT),
    (c"\x1bd", KEY_KILL_WORD_RIGHT),
    (c"\x1bD", KEY_KILL_WORD_RIGHT),
    /* Alt with Backspace */
    (c"\x1b\x7f", KEY_KILL_WORD_LEFT),
    (c"\x1b\x08", KEY_KILL_WORD_LEFT),
];

/// Defines [`EDITING_KEYS`] as long as it exists: in the views these keys stay sequences that
/// start with `<Esc>`, which can be bound in the tigrc (see `init_display()`).
struct EditingKeys {
    /// What the sequences meant before.  0 is for nothing, which also removes a definition.
    previous: [i32; EDITING_KEYS.len()],
}

impl EditingKeys {
    fn define() -> EditingKeys {
        let previous = EDITING_KEYS.map(|(sequence, _)| key_defined(sequence));

        for ((sequence, value), previous) in EDITING_KEYS.iter().zip(previous) {
            /* A negative value: it is the start of another key. */
            if previous >= 0 {
                define_key(Some(sequence), *value);
            }
        }
        EditingKeys { previous }
    }
}

impl Drop for EditingKeys {
    fn drop(&mut self) {
        for ((sequence, _), previous) in EDITING_KEYS.iter().zip(self.previous) {
            if previous >= 0 {
                define_key(Some(sequence), previous);
            }
        }
    }
}

fn prompt_key(key: &Key, is_empty: bool) -> PromptKey {
    use EditCommand::*;
    use PromptKey::*;

    if key.modifiers.control {
        return match key_to_control(key).to_ascii_uppercase() {
            b'A' => Edit(MoveToStart),
            b'B' => Edit(MoveLeft),
            b'C' | b'G' => Cancel,
            b'D' if is_empty => Cancel,
            b'D' => Edit(DeleteRight),
            b'E' => Edit(MoveToEnd),
            b'F' => Edit(MoveRight),
            b'H' if is_empty => Cancel,
            b'H' => Edit(DeleteLeft),
            b'J' => Accept,
            b'K' => Edit(KillToEnd),
            b'N' => NewerEntry,
            b'P' => OlderEntry,
            b'U' => Edit(KillToStart),
            b'W' => Edit(KillArgumentLeft),
            b'Y' => Edit(Yank),
            _ => Ignore,
        };
    }
    if key.modifiers.multibytes {
        return if unicode_width(key_to_unicode(key), 8) == 0 { Ignore } else { Insert };
    }

    match key.value {
        KEY_RETURN | KEY_ENTER => Accept,
        KEY_ESC => Cancel,
        KEY_BACKSPACE if is_empty => Cancel,
        KEY_BACKSPACE => Edit(DeleteLeft),
        KEY_DC => Edit(DeleteRight),
        KEY_LEFT => Edit(MoveLeft),
        KEY_RIGHT => Edit(MoveRight),
        KEY_HOME => Edit(MoveToStart),
        KEY_END => Edit(MoveToEnd),
        KEY_UP => OlderEntry,
        KEY_DOWN => NewerEntry,
        KEY_WORD_LEFT => Edit(MoveWordLeft),
        KEY_WORD_RIGHT => Edit(MoveWordRight),
        KEY_KILL_WORD_LEFT => Edit(KillWordLeft),
        KEY_KILL_WORD_RIGHT => Edit(KillWordRight),
        _ => Ignore,
    }
}

/// Show the line and return the column of the cursor.
fn draw_prompt(prompt: &[u8], editor: &mut LineEditor) -> i32 {
    /* The last column is for the cursor behind the text. */
    let last_column = (COLS() - 1).max(1);
    let prompt_width = utf8_width(prompt);
    let (text, cursor_column) = editor.visible_text((last_column - prompt_width).max(1));

    update_status!("%s%s", prompt, text);
    /* `get_input()` takes 0 for no prompt. */
    let cursor_column = (prompt_width + cursor_column).clamp(1, last_column);
    /* wgetch() puts the cursor of the terminal where that of the window is. */
    wmove(status_win(), 0, cursor_column);
    cursor_column
}

/// Let the user enter a line; `None` when cancelled.
pub fn read_prompt(prompt: &[u8], kind: HistoryKind) -> Option<BString> {
    let prompt = cstr(prompt);
    let mut editor = LineEditor::default();
    let mut history = HistoryPosition::new(kind);
    let mut key = Key::default();
    let editing_keys = EditingKeys::define();

    curs_set(1);
    let is_accepted = loop {
        let cursor_column = draw_prompt(prompt, &mut editor);

        get_input(cursor_column, &mut key);
        match prompt_key(&key, editor.text().is_empty()) {
            PromptKey::Insert if editor.text().len() + key.bytes().len() >= SIZEOF_STR => {
                report!("Input string too long");
                curs_set(0);
                return None;
            }
            PromptKey::Insert => editor.insert(key.bytes()),
            PromptKey::Edit(command) => editor.apply(command),
            PromptKey::OlderEntry => {
                if let Some(entry) = history.older(editor.text()) {
                    editor.set_text(entry);
                }
            }
            PromptKey::NewerEntry => {
                if let Some(entry) = history.newer() {
                    editor.set_text(entry);
                }
            }
            PromptKey::Accept => break true,
            PromptKey::Cancel => break false,
            PromptKey::Ignore => {}
        }
    };
    drop(editing_keys);
    curs_set(0);
    report_clear();

    if !is_accepted {
        return None;
    }
    add_to_history(kind, editor.text());
    Some(editor.into_text())
}

pub fn prompt_init() {}

/// C `prompt_menu(prompt, items, &selected)`.
pub fn prompt_menu(prompt: &[u8], items: &[MenuItem], selected: &mut i32) -> bool {
    let mut status = INPUT_OK;
    let mut buf = BString::new();
    let mut key = Key::default();
    let size = items.len() as i32;

    assert!(size > 0);

    curs_set(1);
    while status == INPUT_OK {
        let item = &items[*selected as usize];
        let hotkey = [b' ', b'[', item.hotkey as u8, b']'];

        if !string_format!(buf, 128, "(%d of %d)", *selected + 1, size) {
            buf.clear();
        }

        update_status_with_context!(Some(&buf[..]), "%s %s%s", prompt, item.text, if item.hotkey != 0 { &hotkey[..] } else { &b""[..] });

        let input = get_input(COLS() - 1, &mut key);

        if input == KEY_RETURN || input == KEY_ENTER || input == b'\n' as i32 {
            status = INPUT_STOP;
        } else if input == KEY_LEFT || input == KEY_UP {
            *selected -= 1;
            if *selected < 0 {
                *selected = size - 1;
            }
        } else if input == KEY_RIGHT || input == KEY_DOWN {
            *selected = (*selected + 1) % size;
        } else if input == KEY_ESC {
            status = INPUT_CANCEL;
        } else {
            if key_to_control(&key) == b'C' {
                status = INPUT_CANCEL;
                continue;
            }

            /* C reads `key.data.bytes[0]` of the union: the first text byte, or the low
             * byte of the key value for special keys. */
            let byte0 = if key.modifiers.multibytes { key.bytes[0] } else { key.value as u8 };

            for (i, item) in items.iter().enumerate() {
                if item.hotkey == byte0 as i8 as i32 {
                    *selected = i as i32;
                    status = INPUT_STOP;
                    break;
                }
            }

            /* Issue #271: j/k move and q leaves the menu like in the views, unless the
             * key is the hotkey of an item. */
            if status == INPUT_OK && key.modifiers.multibytes && !key.modifiers.control && key.bytes().len() == 1 {
                match byte0 {
                    b'k' => *selected = if *selected == 0 { size - 1 } else { *selected - 1 },
                    b'j' => *selected = (*selected + 1) % size,
                    b'q' => status = INPUT_CANCEL,
                    _ => {}
                }
            }
        }
    }
    curs_set(0);

    report_clear();

    status != INPUT_CANCEL
}

/// `static struct option_info option_toggles[]`.
static OPTION_TOGGLES: Global<Option<Box<[OptionInfo; OPTION_INFO_SIZE]>>> = Global::new(None);

fn option_toggles() -> &'static mut [OptionInfo; OPTION_INFO_SIZE] {
    OPTION_TOGGLES.get().get_or_insert_with(|| Box::new(option_info_table()))
}

fn find_arg<S: AsRef<[u8]>>(argv: &[S], arg: &[u8]) -> bool {
    argv.iter().any(|a| strcmp(a.as_ref(), arg) == 0)
}

/// The `Success()` macro of C `prompt_toggle_option()`: formats the option name as a suffix
/// to the view name; `value` is the already formatted option value.
fn toggle_success(view: V, prefix: &[u8], name: &[u8], value: &[u8]) -> StatusCode {
    if !prefix.is_empty() {
        success!(":set %s-view-%s = %s", view.name, name, value)
    } else {
        success!(":set %s = %s", name, value)
    }
}

fn prompt_toggle_option(view: V, argv: &[&[u8]], prefix: &[u8], toggle: &OptionInfo, flags: &mut ViewFlag) -> StatusCode {
    let mut name = BString::new();

    if !enum_name_prefixed(&mut name, SIZEOF_STR, prefix, toggle.name.as_bytes()) {
        return error!("Failed to toggle option %s", toggle.name);
    }

    *flags = toggle.flags;

    if toggle.type_ == "bool" {
        let OptionValue::Bool(value) = toggle.value else {
            return error!("Unsupported `:toggle %s` (%s)", name, toggle.type_);
        };
        let opt_value = unsafe { &mut *value };

        *opt_value = !*opt_value;
        if toggle.value.addr() == std::ptr::addr_of!(opt().mouse) as usize {
            enable_mouse(*opt_value);
        }
        toggle_success(view, prefix, &name, if *opt_value { b"yes" } else { b"no" })
    } else if toggle.type_.starts_with("enum") {
        let type_ = toggle.type_.as_bytes().get("enum ".len()..).unwrap_or(b"");
        let (OptionValue::Enum(value), Some(map)) = (toggle.value, find_enum_map(type_)) else {
            /* C dereferences a NULL map here (only reachable for `enum line_type`). */
            return error!("Unsupported `:toggle %s` (%s)", name, toggle.type_);
        };
        let opt_value = unsafe { &mut *value };

        *opt_value = ((*opt_value as u32 as usize).wrapping_add(1) % map.size()) as i32;
        toggle_success(view, prefix, &name, &enum_name(map.entries[*opt_value as usize].name))
    } else if toggle.type_ == "int" {
        let OptionValue::Int(value) = toggle.value else {
            return error!("Unsupported `:toggle %s` (%s)", name, toggle.type_);
        };
        let arg: &[u8] = argv.get(2).copied().unwrap_or(b"1");
        let mut diff = atoi(arg);
        let opt_value = unsafe { &mut *value };
        let is_diff_context = toggle.value.addr() == std::ptr::addr_of!(opt().diff_context) as usize;

        if diff == 0 {
            diff = if arg.first() == Some(&b'-') { -1 } else { 1 };
        }

        if is_diff_context && *opt_value < 0 {
            *opt_value = opt_value.wrapping_neg();
        }
        if is_diff_context && diff < 0 {
            if *opt_value == 0 {
                return error!("Diff context cannot be less than zero");
            }
            if *opt_value < diff.wrapping_neg() {
                diff = opt_value.wrapping_neg();
            }
        }

        if strstr(&name, b"commit-title-overflow").is_some() {
            *opt_value = if *opt_value != 0 { opt_value.wrapping_neg() } else { 50 };
            if *opt_value < 0 {
                return toggle_success(view, prefix, &name, b"no");
            }
            diff = 0;
        }

        *opt_value = opt_value.wrapping_add(diff);
        toggle_success(view, prefix, &name, &bformat!("%d", *opt_value))
    } else if toggle.type_ == "double" {
        let OptionValue::Double(value) = toggle.value else {
            return error!("Unsupported `:toggle %s` (%s)", name, toggle.type_);
        };
        let mut arg: &[u8] = argv.get(2).copied().unwrap_or(b"1.0");
        let opt_value = unsafe { &mut *value };
        let mut sign = 1.0;
        let mut diff = 0.0;

        if arg.first() == Some(&b'-') {
            sign = -1.0;
            arg = &arg[1..];
        }

        if parse_step(&mut diff, arg) != SUCCESS {
            let arg = to_cstring(arg);

            diff = unsafe { libc::strtod(arg.as_ptr(), std::ptr::null_mut()) };
        }

        *opt_value += sign * diff;
        toggle_success(view, prefix, &name, &bformat!("%.2f", *opt_value))
    } else if toggle.type_ == "const char **" {
        let OptionValue::Args(value) = toggle.value else {
            return error!("Unsupported `:toggle %s` (%s)", name, toggle.type_);
        };
        let opt_value: &mut Argv = unsafe { &mut *value };
        let mut found = true;

        if argv.len() <= 2 {
            if !opt_value.is_null() {
                argv_free(opt_value);
            }
            return SUCCESS;
        }

        for arg in &argv[2..] {
            if !find_arg(opt_value, arg) {
                found = false;
                break;
            }
        }

        if found {
            let args = &argv[2..];

            opt_value.vec().retain(|arg| !find_arg(args, arg));
        } else if !argv_copy(opt_value, &argv[2..]) {
            return ERROR_OUT_OF_MEMORY;
        }
        SUCCESS
    } else {
        error!("Unsupported `:toggle %s` (%s)", name, toggle.type_)
    }
}

fn prompt_toggle(view: V, argv: &[&[u8]], flags: &mut ViewFlag) -> StatusCode {
    let Some(&option) = argv.get(1) else {
        return error!("%s", "No option name given to :toggle");
    };

    if enum_equals_static("sort-field", option) || enum_equals_static("sort-order", option) {
        if !view_has_flags(view, VIEW_SORTABLE) {
            return error!("Sorting is not yet supported for the %s view", view.name);
        } else {
            let sort_field = enum_equals_static("sort-field", option);

            sort_view(view, sort_field);

            let value: BString = if sort_field {
                view_column_name(get_sort_field(view))
            } else if view.sort.reverse {
                b"descending".to_vec()
            } else {
                b"ascending".to_vec()
            };

            return success!("set %s = %s", option, value);
        }
    }

    if let Some(toggle) = find_option_info(option_toggles(), b"", option).map(|toggle| *toggle) {
        if (view_has_flags(view, VIEW_FILE_FILTER) && toggle.name == "file_filter")
            || (view_has_flags(view, VIEW_REV_FILTER) && toggle.name == "rev_filter")
        {
            let env = view.env();
            let commit = std::mem::take(&mut env.commit);

            string_copy_rev(&mut env.goto_id, &commit);
            env.commit = commit;
        }
        return prompt_toggle_option(view, argv, b"", &toggle, flags);
    }

    for column in foreach_view_column(view.columns) {
        if let Some((toggle, column_name)) = find_column_option_info(column.type_, &mut column.opt, option) {
            return prompt_toggle_option(view, argv, column_name.as_bytes(), &toggle, flags);
        }
    }

    error!("`:toggle %s` not supported", option)
}

fn prompt_option_flags(view: V, option: &[u8]) -> ViewFlag {
    let mut toggle: Option<OptionInfo> = find_option_info(option_toggles(), b"", option).map(|toggle| *toggle);

    if toggle.is_none_or(|toggle| toggle.flags.is_empty()) {
        if let Some(prefixed) = strstr(option, b"-view-") {
            let option = &cstr(option)[prefixed + "-view-".len()..];

            for column in foreach_view_column(view.columns) {
                toggle = find_column_option_info(column.type_, &mut column.opt, option).map(|(toggle, _)| toggle);
                if let Some(toggle) = toggle {
                    return toggle.flags;
                }
            }
        }
    }

    if let Some(toggle) = toggle {
        return toggle.flags;
    }

    VIEW_NO_FLAGS
}

fn prompt_update_display(flags: ViewFlag) {
    if flags.has(VIEW_RESET_DISPLAY) {
        resize_display();
        redraw_display(true);
    }

    let mut i = 0;
    while i < 2 {
        let Some(view) = display()[i] else { break };
        if view_has_flags(view, flags) && view_can_refresh(view) {
            reload_view(view);
        } else {
            redraw_view(view);
        }
        i += 1;
    }
}

/// C `run_prompt_command(view, argv)`; `view` may be `None` (C `NULL`, e.g. commands from
/// the command line `+<cmd>` before any view is open).
pub fn run_prompt_command<S: AsRef<[u8]>>(view: Option<V>, argv: &[S]) -> Request {
    let argv: Vec<&[u8]> = argv.iter().map(|arg| cstr(arg.as_ref())).collect();

    run_prompt_command_do(view, &argv)
}

/// The view of a prompt command (C dereferences `view` unconditionally in these places).
#[inline]
fn prompt_view(view: Option<V>) -> V {
    view.expect("run_prompt_command: the command needs a view")
}

fn run_prompt_command_do(view: Option<V>, argv: &[&[u8]]) -> Request {
    let Some(&cmd) = argv.first() else {
        return REQ_NONE;
    };
    let cmdlen = cmd.len();

    if string_isnumber(cmd) {
        let view = prompt_view(view);
        let file_lines = shows_file_line_numbers(view);
        let last = if file_lines { i32::MAX } else { numbered_lines(view) as i32 };
        let mut lineno = 0;

        if parse_int(&mut lineno, cmd, 0, last) != SUCCESS {
            report!("Unable to parse '%s' as a line number", cmd);
        } else if file_lines {
            goto_file_line(view, lineno as u32);
        } else {
            select_view_line(view, view_line_of(view, lineno as usize));
            report_clear();
        }
    } else if iscommit(cmd) {
        goto_id(prompt_view(view), cmd, true, true);
        return REQ_NONE;
    } else if cmdlen > 1 && (cmd[0] == b'/' || cmd[0] == b'?') {
        let view = prompt_view(view);
        let mut search = BString::new();

        if !argv_to_string(argv, &mut search, SIZEOF_STR, b" ") {
            report!("Failed to copy search string");
            return REQ_NONE;
        }

        let pattern = search.get(1..).unwrap_or(b"");

        if strcmp(pattern, &view.env().search) == 0 {
            return if cmd[0] == b'/' { REQ_FIND_NEXT } else { REQ_FIND_PREV };
        }

        string_ncopy(&mut view.env().search, SIZEOF_STR, pattern);
        return if cmd[0] == b'/' { REQ_FIND_NEXT } else { REQ_FIND_PREV };
    } else if cmdlen > 1 && cmd[0] == b'!' {
        let view = prompt_view(view);
        let mut next = pager_view();

        /* Trim the leading '!'. */
        let mut fmt_argv: Vec<&[u8]> = argv.to_vec();
        fmt_argv[0] = &cmd[1..];

        let copied = argv_format(view.env(), &mut next.argv, &fmt_argv, argv_flag_file_filter | argv_flag_rev_filter);

        if !copied {
            report!("Argument formatting failed");
        } else {
            /* When running random commands, initially show the
             * command in the title. However, it maybe later be
             * overwritten if a commit line is selected. */
            let next_argv = std::mem::take(&mut next.argv);

            argv_to_string(&next_argv, &mut next.ref_, SIZEOF_REF, b" ");
            next.argv = next_argv;

            next.dir = None;
            open_pager_view(Some(view), OPEN_PREPARED | OPEN_WITH_STDERR);
        }
    } else if cmd == b"goto" {
        match argv.get(1) {
            Some(arg) if !arg.is_empty() => goto_id(prompt_view(view), arg, true, true),
            _ => report!("goto requires an argument"),
        }
        return REQ_NONE;
    } else if cmd == b"echo" {
        let mut fmt_argv = Argv::new();
        let mut text = BString::new();

        if argv.get(1).is_some_and(|arg| !arg.is_empty())
            && (!argv_format(prompt_view(view).env(), &mut fmt_argv, &argv[1..], argv_flag_file_filter | argv_flag_rev_filter)
                || !argv_to_string(&fmt_argv, &mut text, SIZEOF_STR, b" "))
        {
            report!("Failed to format echo string");
            return REQ_NONE;
        }

        report!("%s", text);
        return REQ_NONE;
    } else if cmd == b"save-display" {
        let path: &[u8] = argv.get(1).copied().unwrap_or(b"tig-display.txt");

        if !save_display(path) {
            report!("Failed to save screen to %s", path);
        } else {
            report!("Saved screen to %s", path);
        }
    } else if cmd == b"save-view" {
        let path: &[u8] = argv.get(1).copied().unwrap_or(b"tig-view.txt");

        if !save_view(prompt_view(view), path) {
            report!("Failed to save view to %s", path);
        } else {
            report!("Saved view to %s", path);
        }
    } else if cmd == b"save-options" {
        let path: &[u8] = argv.get(1).copied().unwrap_or(b"tig-options.txt");
        let code = save_options(path);

        if code != SUCCESS {
            report!("Failed to save options: %s", get_status_message(code));
        } else {
            report!("Saved options to %s", path);
        }
    } else if cmd == b"exec" {
        let view = prompt_view(view);
        let mut flags = RunRequestFlags::default();
        let mut skip = 0;
        let code = parse_run_request_flags(&mut flags, &argv[1..], &mut skip);

        if code != SUCCESS {
            report!("Failed to execute command: %s", get_status_message(code));
        } else {
            /* C parses the flags in place: the request's first argument starts after them. */
            let mut req_argv = Argv::from_slice(&argv[1..]);

            if let Some(first) = req_argv.vec().first_mut() {
                first.drain(..skip.min(first.len()));
            }

            let mut req = RunRequest { keymap: view.keymap.expect("view keymap"), flags, argv: req_argv, help: (0, 0) };

            return exec_run_request(view, &mut req);
        }
    } else if cmd == b"toggle" {
        let mut flags = VIEW_NO_FLAGS;
        let code = prompt_toggle(prompt_view(view), argv, &mut flags);
        let action = get_status_message(code);

        if code != SUCCESS {
            report!("%s", action);
            return REQ_NONE;
        }

        /* C keeps pointing at the static message buffer while the display is updated:
         * show whatever it holds afterwards. */
        let has_action = !cstr(action).is_empty();

        prompt_update_display(flags);

        if has_action {
            let action = get_status_message(ERROR_CUSTOM_MESSAGE);

            if !cstr(action).is_empty() {
                report!("%s", action);
            }
        }
    } else if cmd == b"script" {
        let code = open_script_opt(argv.get(1).copied());

        if code != SUCCESS {
            report!("%s", get_status_message(code));
        }
        return REQ_NONE;
    } else {
        let view = prompt_view(view);

        /* Try :<key> */
        let key = Key::from_bytes(cmd, false);
        let request = get_keybinding(view.keymap.expect("view keymap"), std::slice::from_ref(&key), None);
        if request != REQ_UNKNOWN {
            return request;
        }

        /* Try :<command> */
        let request = get_request(cmd);
        if request != REQ_UNKNOWN {
            return request;
        }

        let code = set_option(cmd, &argv[1..]);
        if code != SUCCESS {
            report!("%s", get_status_message(code));
            return REQ_NONE;
        }

        if cmd == b"set" {
            let flags = prompt_option_flags(view, argv.get(1).copied().unwrap_or(b""));

            if !flags.is_empty() {
                prompt_update_display(flags);
                return REQ_NONE;
            }
        }

        if cmd == b"color" {
            init_colors();
        }
        resize_display();
        redraw_display(true);
    }
    REQ_NONE
}

pub fn exec_run_request(mut view: V, req: &mut RunRequest) -> Request {
    let mut argv = Argv::new();
    let mut confirmed;
    let mut request = REQ_NONE;
    let mut cmd = BString::new();
    let mut req_argv = Argv::new();
    /* req may be invalid after run_prompt_command if run_request
     * is reallocated, so use a copy of the flags. */
    let req_flags = req.flags;

    if !argv_to_string(&req.argv, &mut cmd, SIZEOF_MED_STR, b" ")
        || !argv_from_string_no_quotes(&mut req_argv, &cmd)
        || !argv_format(view.env(), &mut argv, &req_argv, argv_flag_file_filter | argv_flag_rev_filter | argv_flag_preserve_empty)
        || argv.is_null()
    {
        report!("Failed to format arguments");
        return REQ_NONE;
    }

    /* PR #1378: the confirmation also applies to internal commands. */
    confirmed = !req_flags.confirm;

    if req_flags.confirm {
        let mut cmd = BString::new();
        let mut prompt = BString::new();
        let and_exit = if req_flags.exit { " and exit" } else { "" };

        if argv_to_string_quoted(&argv, &mut cmd, SIZEOF_STR, b" ")
            && string_format!(prompt, SIZEOF_STR, "Run `%s`%s?", cmd, and_exit)
            && prompt_yesno(&prompt)
        {
            confirmed = true;
        }
    }

    if confirmed {
        if req_flags.internal {
            request = run_prompt_command(Some(view), &argv);
        } else {
            let cdup = repo().cdup.clone();

            open_external_viewer(&argv, Some(&cdup), req_flags.silent, !req_flags.exit, req_flags.echo, req_flags.quick, false, b"");
        }
    }

    drop(argv);

    if request == REQ_NONE {
        if req_flags.confirm && !confirmed {
            request = REQ_NONE;
        } else if req_flags.exit {
            request = REQ_QUIT;
        } else if !req_flags.internal && watch_dirty(&mut view.watch) {
            request = REQ_REFRESH;
        }
    }

    request
}

#[inline(never)]
pub fn open_prompt(view: V) -> Request {
    let mut argv = Argv::new();

    let cmd = if is_script_executing() {
        read_prompt_incremental(b" ", false, true, &mut prompt_script_handler)
    } else {
        read_prompt(b":", HistoryKind::Command)
    };

    if let Some(cmd) = &cmd {
        if !cstr(cmd).is_empty() && !argv_from_string(&mut argv, cmd) {
            report!("Too many arguments");
            return REQ_NONE;
        }
    }

    match &cmd {
        Some(cmd) if !cstr(cmd).is_empty() => {}
        _ => {
            report_clear();
            return REQ_NONE;
        }
    }

    run_prompt_command(Some(view), &argv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_keys() {
        use EditCommand::*;
        let control = |letter: &[u8]| Key::from_bytes(letter, true);

        assert_eq!(prompt_key(&control(b"W"), false), PromptKey::Edit(KillArgumentLeft));
        /* As in a script: `<Ctrl-w>` */
        assert_eq!(prompt_key(&control(b"w"), false), PromptKey::Edit(KillArgumentLeft));
        assert_eq!(prompt_key(&control(b"X"), false), PromptKey::Ignore);
        assert_eq!(prompt_key(&control(b"D"), false), PromptKey::Edit(DeleteRight));
        assert_eq!(prompt_key(&control(b"D"), true), PromptKey::Cancel);
        assert_eq!(prompt_key(&Key::from_value(KEY_BACKSPACE), true), PromptKey::Cancel);
        assert_eq!(prompt_key(&Key::from_value(KEY_WORD_LEFT), false), PromptKey::Edit(MoveWordLeft));
        assert_eq!(prompt_key(&Key::from_value(KEY_UP), false), PromptKey::OlderEntry);
        assert_eq!(prompt_key(&Key::from_bytes("字".as_bytes(), false), false), PromptKey::Insert);
    }
}
