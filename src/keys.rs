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

//! keys.c / keys.h — keymaps, key bindings, run requests.

use std::ops::{Deref, DerefMut};

use crate::argv::{argv_append, Argv};
use crate::curses::*;
use crate::request::{foreach_request, get_request_name, Request, RequestInfo, REQ_NONE, REQ_RUN_REQUESTS, REQ_UNKNOWN};
use crate::string::{
    ascii_toupper, cstr, prefixcmp, strchr, strcmp, strncasecmp, strncmp, utf8_char_length, utf8_to_unicode, BString,
};
use crate::tig::{BUFSIZ, KEY_ESC, KEY_RETURN, KEY_TAB, SIZEOF_STR, VIEW_INFO};
use crate::util::{detach, Global, StatusCode, StatusCode::*};

/*
 * Keys
 */

/// `struct keybinding` (private to keys.c in C; public here so `Keymap` can own them).
/// C `keys` is `key.len()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keybinding {
    pub request: Request,
    pub key: Vec<Key>,
}

/// `struct keymap`.  C `data`/`size` is the `data` vector.
#[derive(Debug)]
pub struct Keymap {
    pub name: &'static str,
    pub data: Vec<Keybinding>,
    pub hidden: bool,
}

impl Keymap {
    pub const fn new(name: &'static str) -> Keymap {
        Keymap { name, data: Vec::new(), hidden: false }
    }
}

/// `struct keymap *`: copyable handle to one of the static keymaps (never dangling: the
/// keymap table lives for the whole program).  Compare handles with `==` where C compares
/// pointers.  A nullable `struct keymap *` is `Option<KeymapRef>`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeymapRef(pub *mut Keymap);

impl KeymapRef {
    #[inline]
    pub fn get(self) -> &'static mut Keymap {
        unsafe { &mut *self.0 }
    }
}

impl Deref for KeymapRef {
    type Target = Keymap;
    #[inline]
    fn deref(&self) -> &Keymap {
        unsafe { &*self.0 }
    }
}

impl DerefMut for KeymapRef {
    #[inline]
    fn deref_mut(&mut self) -> &mut Keymap {
        unsafe { &mut *self.0 }
    }
}

/// `key.modifiers`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct KeyModifiers {
    pub control: bool,
    pub multibytes: bool,
}

/// `struct key`.
///
/// C has `union { int value; char bytes[7]; } data`.  Here both members exist side by side;
/// keep the unused one zeroed so that `==` matches C's `memcmp()` of two keys:
/// `modifiers.multibytes` set <=> `bytes` holds a NUL-terminated UTF-8 sequence and `value`
/// is 0; otherwise `value` holds a curses key code / control char and `bytes` is all zero.
/// Use [`Key::from_value`] / [`Key::from_bytes`] or start from `Key::default()` (C `{{0}}`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Key {
    /// `data.value`
    pub value: i32,
    /// `data.bytes` (NUL-terminated; at most 6 bytes used)
    pub bytes: [u8; 7],
    pub modifiers: KeyModifiers,
}

impl Key {
    /// A special (non-text) key: `key.data.value = value`.
    pub const fn from_value(value: i32) -> Key {
        Key { value, bytes: [0; 7], modifiers: KeyModifiers { control: false, multibytes: false } }
    }

    /// A text key: `key.modifiers.multibytes = 1; strncpy(key.data.bytes, bytes, 6)`.
    pub fn from_bytes(bytes: &[u8], control: bool) -> Key {
        let mut key = Key::default();
        let len = crate::string::cstr(bytes).len().min(6);
        key.bytes[..len].copy_from_slice(&bytes[..len]);
        key.modifiers.multibytes = true;
        key.modifiers.control = control;
        key
    }

    /// `key.data.bytes` as a C string (up to the NUL).
    #[inline]
    pub fn bytes(&self) -> &[u8] {
        crate::string::cstr(&self.bytes)
    }
}

#[inline]
pub fn key_to_value(key: &Key) -> i32 {
    if key.modifiers.multibytes {
        0
    } else {
        key.value
    }
}

#[inline]
pub fn key_to_unicode(key: &Key) -> u64 {
    if key.modifiers.multibytes {
        crate::string::utf8_to_unicode(key.bytes())
    } else {
        0
    }
}

#[inline]
pub fn key_to_control(key: &Key) -> u8 {
    if key.modifiers.control && key.modifiers.multibytes && key.bytes().len() == 1 {
        key.bytes[0]
    } else {
        0
    }
}

/// `static struct keymap keymaps[]`: `generic`, `search`, then one per view in `VIEW_INFO`
/// order.
static KEYMAPS: Global<[Keymap; 2 + VIEW_INFO.len()]> = Global::new([
    Keymap::new("generic"),
    Keymap::new("search"),
    Keymap::new(VIEW_INFO[0].1),
    Keymap::new(VIEW_INFO[1].1),
    Keymap::new(VIEW_INFO[2].1),
    Keymap::new(VIEW_INFO[3].1),
    Keymap::new(VIEW_INFO[4].1),
    Keymap::new(VIEW_INFO[5].1),
    Keymap::new(VIEW_INFO[6].1),
    Keymap::new(VIEW_INFO[7].1),
    Keymap::new(VIEW_INFO[8].1),
    Keymap::new(VIEW_INFO[9].1),
    Keymap::new(VIEW_INFO[10].1),
    Keymap::new(VIEW_INFO[11].1),
    Keymap::new(VIEW_INFO[12].1),
    Keymap::new(VIEW_INFO[13].1),
]);

/// Number of keymaps (`ARRAY_SIZE(keymaps)`).
const KEYMAPS_SIZE: usize = 2 + VIEW_INFO.len();

/// `&keymaps[i]`.
#[inline]
fn keymap_at(i: usize) -> KeymapRef {
    KeymapRef(&mut KEYMAPS.get()[i])
}

/// `generic_keymap`.
#[inline]
fn generic_keymap() -> KeymapRef {
    keymap_at(0)
}

#[inline]
fn is_generic_keymap(keymap: KeymapRef) -> bool {
    keymap == generic_keymap()
}

/// `search_keymap`.
#[inline]
fn search_keymap() -> KeymapRef {
    keymap_at(1)
}

#[inline]
fn is_search_keymap(keymap: KeymapRef) -> bool {
    keymap == search_keymap()
}

/// C `get_keymap(name, namelen)`: NB matches by `strncasecmp(keymap.name, name, namelen)`,
/// i.e. `name` may be a prefix.  Keymaps: `generic`, `search`, then one per view in
/// `VIEW_INFO` order.
pub fn get_keymap(name: &[u8]) -> Option<KeymapRef> {
    let namelen = name.len();

    for i in 0..KEYMAPS_SIZE {
        if strncasecmp(keymap_at(i).name.as_bytes(), name, namelen) == 0 {
            return Some(keymap_at(i));
        }
    }

    None
}

pub fn update_keymap_visibility(name: &[u8]) -> bool {
    let namelen = name.len();
    let mut changed = false;

    /* Skip generic and search keymaps. */
    for i in 2..KEYMAPS_SIZE {
        let mut keymap = keymap_at(i);
        let hidden = strncmp(keymap.name.as_bytes(), name, namelen) != 0;

        if keymap.hidden != hidden {
            keymap.hidden = hidden;
            changed = true;
        }
    }
    changed
}

fn keybinding_matches(keybinding: &Keybinding, key: &[Key], conflict_ptr: Option<&mut bool>) -> bool {
    let mut conflict = false;

    if keybinding.key.len() < key.len() {
        return false;
    }

    for (key1, key2) in keybinding.key.iter().zip(key) {
        if key1.modifiers.control
            && key1.modifiers.multibytes
            && key1.modifiers == key2.modifiers
            && key1.bytes().len() == 1
            && key2.bytes().len() == 1
        {
            let c1 = key1.bytes[0] as i8 as i32;
            let c2 = key2.bytes[0] as i8 as i32;

            if ascii_toupper(c1) != ascii_toupper(c2) {
                return false;
            }
            if c1 != c2 {
                conflict = true;
            }
        } else if key1 != key2 {
            return false;
        }
    }

    if let Some(conflict_ptr) = conflict_ptr {
        if keybinding.request != REQ_NONE {
            *conflict_ptr = conflict;
        }
    }
    true
}

fn keybinding_equals(keybinding: &Keybinding, key: &[Key], conflict_ptr: Option<&mut bool>) -> bool {
    if keybinding.key.len() != key.len() {
        return false;
    }
    keybinding_matches(keybinding, key, conflict_ptr)
}

fn del_keybinding(key: &[Key]) -> StatusCode {
    let mut found = false;

    for i in 0..KEYMAPS_SIZE {
        let table = keymap_at(i).get();

        /* NB: C shares the loop counter with the loop that closes the gap, so at most one
         * binding is removed per keymap. */
        if let Some(j) = table.data.iter().position(|keybinding| keybinding_equals(keybinding, key, None)) {
            found = true;
            table.data.remove(j);
        }
    }

    if found {
        SUCCESS
    } else {
        error!("No keybinding found for %s", get_key_name(key, false))
    }
}

pub fn add_keybinding(table: KeymapRef, request: Request, key: &[Key]) -> StatusCode {
    let mut conflict = false;

    if is_generic_keymap(table) && request == REQ_NONE {
        return del_keybinding(key);
    }

    let table = table.get();
    for keybinding in table.data.iter_mut() {
        if keybinding_equals(keybinding, key, Some(&mut conflict)) {
            let old_request = keybinding.request;

            keybinding.request = request;
            if !conflict {
                return SUCCESS;
            }

            let old_name = get_request_name(old_request);
            return error!(
                "Key binding for %s and %s conflict; keys using Ctrl are case insensitive",
                old_name,
                get_request_name(request)
            );
        }
    }

    table.data.push(Keybinding { request, key: key.to_vec() });
    SUCCESS
}

fn get_keybinding_in_keymap(keymap: KeymapRef, key: &[Key], mut matches: Option<&mut i32>) -> Request {
    let mut request = REQ_UNKNOWN;

    for keybinding in keymap.data.iter() {
        if keybinding_matches(keybinding, key, None) {
            if let Some(matches) = matches.as_deref_mut() {
                if keybinding.request != REQ_NONE {
                    *matches += 1;
                }
            }
            /* Overriding keybindings, might have been added
             * at the end of the keymap so we need to
             * iterate all keybindings. */
            if keybinding.key.len() == key.len() {
                request = keybinding.request;
            }
        }
    }

    request
}

/// Looks for a key binding first in the given keymap, then in the generic keymap.
/// `matches` (C: `int *matches`, may be NULL) counts bindings that have `key` as a prefix.
pub fn get_keybinding(keymap: KeymapRef, key: &[Key], mut matches: Option<&mut i32>) -> Request {
    let mut request = get_keybinding_in_keymap(keymap, key, matches.as_deref_mut());

    if !is_search_keymap(keymap) {
        let mut generic_matches = 0;
        let generic_request = get_keybinding_in_keymap(generic_keymap(), key, Some(&mut generic_matches));

        /* Include generic matches iff there are more than one
         * so unbound keys in the current keymap still override
         * generic keys while still ensuring that the key combo
         * handler continues to wait for more keys if there is
         * another possible match. E.g. while in `main` view:
         *
         *   bind generic q  quit  # 'q' will quit
         *   bind main    q  none  # 'q' will do nothing
         *   bind generic qa quit  # 'qa' will quit
         *   bind main    qn next  # 'qn' will move to next entry
         */
        if let Some(matches) = matches {
            if request == REQ_UNKNOWN || generic_matches > 1 {
                *matches += generic_matches;
            }
        }
        if request == REQ_UNKNOWN {
            request = generic_request;
        }
    }

    if request == REQ_NONE {
        REQ_UNKNOWN
    } else {
        request
    }
}

/// `struct key_mapping`.
struct KeyMapping {
    name: &'static str,
    value: i32,
}

const fn key_mapping(name: &'static str, value: i32) -> KeyMapping {
    KeyMapping { name, value }
}

static KEY_MAPPINGS: [KeyMapping; 56] = [
    key_mapping("Enter", KEY_RETURN),
    key_mapping("Space", b' ' as i32),
    key_mapping("Backspace", KEY_BACKSPACE),
    key_mapping("Tab", KEY_TAB),
    key_mapping("Escape", KEY_ESC),
    key_mapping("Esc", KEY_ESC),
    key_mapping("Left", KEY_LEFT),
    key_mapping("Right", KEY_RIGHT),
    key_mapping("Up", KEY_UP),
    key_mapping("Down", KEY_DOWN),
    key_mapping("Insert", KEY_IC),
    key_mapping("Ins", KEY_IC),
    key_mapping("Delete", KEY_DC),
    key_mapping("Del", KEY_DC),
    key_mapping("Hash", b'#' as i32),
    key_mapping("Home", KEY_HOME),
    key_mapping("End", KEY_END),
    key_mapping("PageUp", KEY_PPAGE),
    key_mapping("PgUp", KEY_PPAGE),
    key_mapping("PageDown", KEY_NPAGE),
    key_mapping("PgDown", KEY_NPAGE),
    key_mapping("LessThan", b'<' as i32),
    key_mapping("LT", b'<' as i32),
    key_mapping("F1", KEY_F(1)),
    key_mapping("F2", KEY_F(2)),
    key_mapping("F3", KEY_F(3)),
    key_mapping("F4", KEY_F(4)),
    key_mapping("F5", KEY_F(5)),
    key_mapping("F6", KEY_F(6)),
    key_mapping("F7", KEY_F(7)),
    key_mapping("F8", KEY_F(8)),
    key_mapping("F9", KEY_F(9)),
    key_mapping("F10", KEY_F(10)),
    key_mapping("F11", KEY_F(11)),
    key_mapping("F12", KEY_F(12)),
    key_mapping("F13", KEY_F(13)),
    key_mapping("F14", KEY_F(14)),
    key_mapping("F15", KEY_F(15)),
    key_mapping("F16", KEY_F(16)),
    key_mapping("F17", KEY_F(17)),
    key_mapping("F18", KEY_F(18)),
    key_mapping("F19", KEY_F(19)),
    key_mapping("ScrollBack", KEY_SR),
    key_mapping("SBack", KEY_SR),
    key_mapping("ScrollFwd", KEY_SF),
    key_mapping("SFwd", KEY_SF),
    key_mapping("BackTab", KEY_BTAB),
    key_mapping("ShiftTab", KEY_BTAB),
    key_mapping("ShiftLeft", KEY_SLEFT),
    key_mapping("ShiftRight", KEY_SRIGHT),
    key_mapping("ShiftDelete", KEY_SDC),
    key_mapping("ShiftDel", KEY_SDC),
    key_mapping("ShiftHome", KEY_SHOME),
    key_mapping("ShiftEnd", KEY_SEND),
    key_mapping("SingleQuote", b'\'' as i32),
    key_mapping("DoubleQuote", b'"' as i32),
];

fn get_key_mapping(name: &[u8]) -> Option<&'static KeyMapping> {
    let namelen = name.len();

    KEY_MAPPINGS
        .iter()
        .find(|mapping| namelen == mapping.name.len() && strncasecmp(mapping.name.as_bytes(), name, namelen) == 0)
}

/// C `parse_key_value(key, name_ptr, offset, replacement, end)`.  `end` is the offset of the
/// closing `>` in `*name_ptr`.
fn parse_key_value(
    key: &mut Key,
    name_ptr: &mut &[u8],
    offset: usize,
    replacement: Option<&[u8]>,
    end: Option<usize>,
) -> StatusCode {
    let full: &[u8] = name_ptr;
    let name: &[u8] = match replacement {
        Some(replacement) => replacement,
        None => &full[offset..],
    };
    let namelen = if name.is_empty() { 1 } else { utf8_char_length(name) as usize };

    if name.len() < namelen || utf8_to_unicode(&name[..namelen]) == 0 {
        return error!("Error parsing UTF-8 bytes: %s", name);
    }

    key.bytes[..namelen].copy_from_slice(&name[..namelen]);
    key.modifiers.multibytes = true;
    if let Some(end) = end {
        *name_ptr = &full[end + 1..];
        if replacement.is_none() {
            /* Offset of `nameend` in the key string. */
            let nameend = offset + namelen;

            if nameend + 1 < end {
                return success!("Ignoring text after key mapping: %.*s", (end - nameend) as i32, &full[nameend..]);
            }
        }
    } else {
        *name_ptr = &full[offset + namelen..];
    }

    SUCCESS
}

/// C `get_key_value(&name, &key)`: parse one key from the front of `*name` and advance it.
pub fn get_key_value(name_ptr: &mut &[u8], key: &mut Key) -> StatusCode {
    let name: &[u8] = cstr(name_ptr);
    let mut end = None;

    *name_ptr = name;
    *key = Key::default();

    if name.first() == Some(&b'<') {
        end = strchr(&name[1..], b'>').map(|pos| pos + 1);
        let Some(end_pos) = end else {
            return error!("Missing '>' from key mapping: %s", name);
        };

        if prefixcmp(name, b"<Ctrl-") == 0 {
            key.modifiers.control = true;
            return parse_key_value(key, name_ptr, 6, None, end);
        } else if prefixcmp(name, b"<C-") == 0 {
            key.modifiers.control = true;
            return parse_key_value(key, name_ptr, 3, None, end);
        } else {
            let start = &name[1..end_pos];
            let len = start.len();

            let Some(mapping) = get_key_mapping(start) else {
                return error!("Unknown key mapping: %.*s", len as i32, start);
            };

            /* C: strchr(" #<'\"", mapping->value), which converts the value to char and
             * also matches a NUL byte. */
            if b" #<'\"\0".contains(&(mapping.value as u8)) {
                let replacement = [mapping.value as u8];

                return parse_key_value(key, name_ptr, 0, Some(&replacement), end);
            }

            *name_ptr = &name[end_pos + 1..];
            key.value = mapping.value;
            return SUCCESS;
        }
    }

    if name.first() == Some(&b'^') && name.get(1) == Some(&b'[') {
        return error!("Escape key combo must now use '<Esc>%s' instead of '%s'", &name[2..], name);
    } else if name.first() == Some(&b'^') && name.len() > 1 {
        return error!("Control key mapping must now use '<Ctrl-%s>' instead of '%s'", &name[1..], name);
    }

    parse_key_value(key, name_ptr, 0, None, end)
}

/// `static char buf[SIZEOF_STR]` of `get_key_name()`.  Kept static because C does not reset
/// it: for an empty key sequence the previous name is returned.
static KEY_NAME_BUF: Global<BString> = Global::new(Vec::new());

/// C `get_key_name(key, keys, quote_comma)` (C: static buffer; here an owned copy).
pub fn get_key_name(key: &[Key], quote_comma: bool) -> BString {
    let buf = KEY_NAME_BUF.get();
    let mut pos = 0;

    for key in key {
        let multibytes = key.modifiers.multibytes;
        let mut name: &[u8] = if multibytes { key.bytes() } else { b"" };
        let mut start: &str = "";
        let mut end: &str = "";
        let first = name.first().copied().unwrap_or(0);

        if key.modifiers.control {
            start = "<Ctrl-";
            end = ">";
        } else if first == b',' && quote_comma {
            /* Quote commas so they stand out in the help view. */
            start = "'";
            end = "'";
        }

        /* Use symbolic name for spaces so they are readable. */
        let mut use_symbolic = first == 0 || first == b' ';
        /* When listing keys for :save-options quote illegal characters. */
        if !quote_comma && (first == b'<' || first == b'#') {
            use_symbolic = true;
        }

        if use_symbolic {
            let value = if first != 0 { first as i8 as i32 } else { key.value };

            name = b"<?>";
            for mapping in KEY_MAPPINGS.iter() {
                if mapping.value == value {
                    start = "<";
                    end = ">";
                    name = mapping.name.as_bytes();
                    break;
                }
            }
        }

        if !string_format_from!(*buf, SIZEOF_STR, &mut pos, "%s%s%s", start, name, end) {
            return b"(no key)".to_vec();
        }
    }

    buf.clone()
}

fn append_key(buf: &mut BString, pos: &mut usize, keybinding: &Keybinding, all: bool) -> bool {
    let sep = if *pos > 0 { ", " } else { "" };
    let keyname = get_key_name(&keybinding.key, all);

    string_format_from!(*buf, BUFSIZ, pos, "%s%s", sep, keyname)
}

fn append_keymap_request_keys(buf: &mut BString, pos: &mut usize, request: Request, keymap: KeymapRef, all: bool) -> bool {
    for keybinding in keymap.data.iter() {
        if keybinding.request == request {
            if !append_key(buf, pos, keybinding, all) {
                return false;
            }
            if !all {
                break;
            }
        }
    }

    true
}

/// C `get_keys(keymap, request, all)` (C: static buffer; here an owned copy).
pub fn get_keys(keymap: KeymapRef, request: Request, all: bool) -> BString {
    let mut buf = BString::new();
    let mut pos = 0;

    if !append_keymap_request_keys(&mut buf, &mut pos, request, keymap, all) {
        return b"Too many keybindings!".to_vec();
    }
    if pos > 0 && !all {
        return buf;
    }

    if !is_generic_keymap(keymap) {
        /* Only the generic keymap includes the default keybindings when
         * listing all keys. */
        if all {
            return buf;
        }

        if !append_keymap_request_keys(&mut buf, &mut pos, request, generic_keymap(), all) {
            return b"Too many keybindings!".to_vec();
        }
        if pos != 0 {
            return buf;
        }
    }

    buf
}

/// `get_view_key(view, request)`.  The view's keymap must have been set (`load_view()`).
#[inline(never)]
pub fn get_view_key(view: crate::view::V, request: Request) -> BString {
    get_keys(view.keymap.expect("view keymap"), request, false)
}

/// `struct run_request_flags`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RunRequestFlags {
    pub silent: bool,
    pub confirm: bool,
    pub exit: bool,
    pub internal: bool,
    pub echo: bool,
    pub quick: bool,
}

/// `struct run_request`.
#[derive(Clone, Debug)]
pub struct RunRequest {
    pub keymap: KeymapRef,
    pub flags: RunRequestFlags,
    pub argv: Argv,
    /// `char *help`: the trailing `# comment` of the tigrc `bind` line as a range of
    /// [`RUN_REQUEST_HELP`]; empty when there is none.  Read it with [`RunRequest::help`].
    pub help: (u32, u32),
}

impl RunRequest {
    /// `req->help`: the help text shown in the help view (`None` = C `NULL`; an empty
    /// comment counts as none).
    #[inline]
    pub fn help(&self) -> Option<&'static [u8]> {
        let (start, len) = self.help;

        if len == 0 {
            return None;
        }
        Some(&RUN_REQUEST_HELP.get()[start as usize..(start + len) as usize])
    }

    /// `req->name`: the displayable command, i.e. the flags followed by the arguments.
    pub fn name(&self) -> BString {
        let mut name = format_run_request_flags(self);

        for (i, arg) in self.argv.iter().enumerate() {
            if i > 0 {
                name.push(b' ');
            }
            name.extend_from_slice(cstr(arg));
        }
        name
    }
}

/// `static struct run_request *run_request` + `run_requests`.
static RUN_REQUEST: Global<Vec<RunRequest>> = Global::new(Vec::new());

/// The help texts of all run requests (C: one `strdup()` per request).
static RUN_REQUEST_HELP: Global<Vec<u8>> = Global::new(Vec::new());

const COMMAND_FLAGS: &str = ":!?@<+>";

/// C `parse_run_request_flags(flags, argv)`: parse the `!@?<+>` flag prefix of `argv[0]`.
/// C advances `argv[0]` past the flags in place; here the number of flag bytes consumed is
/// stored in `skip` (the command is `&argv[0][skip..]`).
pub fn parse_run_request_flags<S: AsRef<[u8]>>(flags: &mut RunRequestFlags, argv: &[S], skip: &mut usize) -> StatusCode {
    *skip = 0;

    let Some(arg) = argv.first() else {
        return error!("No arguments");
    };
    let arg = cstr(arg.as_ref());

    /* NB: strchr() also finds the terminating NUL, so an empty command is accepted. */
    if let Some(&c) = arg.first() {
        if !COMMAND_FLAGS.as_bytes().contains(&c) {
            return error!("Unknown command flag '%c'; expected one of %s", c, COMMAND_FLAGS);
        }
    }

    let mut pos = 0;
    while pos < arg.len() {
        match arg[pos] {
            b':' => {
                flags.internal = true;
                pos += 1;
                break;
            }
            b'@' => flags.silent = true,
            b'?' => flags.confirm = true,
            b'<' => flags.exit = true,
            b'+' => flags.echo = true,
            b'>' => flags.quick = true,
            b'!' => {}
            _ => break,
        }
        pos += 1;
    }

    *skip = pos;
    SUCCESS
}

pub fn add_run_request<S: AsRef<[u8]>>(keymap: KeymapRef, key: &[Key], argv: &[S], help: Option<&[u8]>) -> StatusCode {
    let mut flags = RunRequestFlags::default();
    let mut skip = 0;
    let code = parse_run_request_flags(&mut flags, argv, &mut skip);

    if code != SUCCESS {
        return code;
    }

    /* argv_copy() of the array whose first element was advanced past the flags. */
    let mut req_argv = Argv::new();
    for (i, arg) in argv.iter().enumerate() {
        let arg = cstr(arg.as_ref());
        let arg = if i == 0 { &arg[skip..] } else { arg };

        if !argv_append(&mut req_argv, arg) {
            return ERROR_OUT_OF_MEMORY;
        }
    }

    /* If there is help text, then dupe it into the run_request struct */
    let help = match help {
        Some(help) if !help.is_empty() => {
            let texts = RUN_REQUEST_HELP.get();
            let start = texts.len();

            if start + help.len() > u32::MAX as usize {
                return ERROR_OUT_OF_MEMORY;
            }
            texts.extend_from_slice(help);
            (start as u32, help.len() as u32)
        }
        _ => (0, 0),
    };

    let run_request = RUN_REQUEST.get();
    run_request.push(RunRequest { keymap, flags, argv: req_argv, help });
    let run_requests = run_request.len() as i32;

    add_keybinding(keymap, Request(REQ_RUN_REQUESTS.0 + run_requests), key)
}

/// C `get_run_request(request)`: `None` unless `request` is a run request id
/// (`REQ_RUN_REQUESTS + 1 + index`).
pub fn get_run_request(request: Request) -> Option<&'static mut RunRequest> {
    let run_request = RUN_REQUEST.get();

    if request.0 <= REQ_RUN_REQUESTS.0 || request.0 as i64 > REQ_RUN_REQUESTS.0 as i64 + run_request.len() as i64 {
        return None;
    }
    Some(&mut run_request[(request.0 - REQ_RUN_REQUESTS.0 - 1) as usize])
}

/// C `format_run_request_flags(req)` (C: static buffer).
pub fn format_run_request_flags(req: &RunRequest) -> BString {
    let mut flags = [0u8; 8];
    let mut flagspos = 0;

    if req.flags.internal {
        flags[flagspos] = b':';
        flagspos += 1;
    } else {
        flags[flagspos] = b'!'; /* Optional, if other flags are defined */
    }

    if req.flags.silent {
        flags[flagspos] = b'@';
        flagspos += 1;
    }
    if req.flags.confirm {
        flags[flagspos] = b'?';
        flagspos += 1;
    }
    if req.flags.exit {
        flags[flagspos] = b'<';
        flagspos += 1;
    }
    if req.flags.echo {
        flags[flagspos] = b'+';
        flagspos += 1;
    }
    if req.flags.quick {
        flags[flagspos] = b'>';
        flagspos += 1;
    }
    if flagspos > 1 {
        flags[flagspos] = 0;
    }

    cstr(&flags).to_vec()
}

/// `key_visitor_fn` minus the `void *data` (capture it): `(group, keymap, request, key,
/// req_info, run_req) -> bool`.  `group` is `None` when it is the same as for the previous
/// visit; `key` is the formatted key name(s).
pub type KeyVisitorFn<'a> =
    &'a mut dyn FnMut(Option<&'static str>, KeymapRef, Request, &[u8], Option<&'static RequestInfo>, Option<&RunRequest>) -> bool;

/// `struct key_visitor_state` (the visitor is passed alongside).
struct KeyVisitorState {
    keymap: KeymapRef,
    combine_keys: bool,
    group: Option<&'static str>,
}

/// C `state->group == group`: the groups are string literals, compared by address in C.
#[inline]
fn same_group(a: Option<&'static str>, b: Option<&'static str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        _ => false,
    }
}

fn foreach_key_visit(
    state: &mut KeyVisitorState,
    visitor: KeyVisitorFn<'_>,
    group: &'static str,
    request: Request,
    req_info: Option<&'static RequestInfo>,
    run_req: Option<&RunRequest>,
) -> bool {
    let keymap = state.keymap;
    let mut group = Some(group);

    if same_group(state.group, group) {
        group = None;
    }

    if state.combine_keys {
        let key = get_keys(keymap, request, true);

        if key.is_empty() {
            return true;
        }

        if group.is_some() {
            state.group = group;
        }
        return visitor(group, keymap, request, &key, req_info, run_req);
    }

    let mut i = 0;
    while i < keymap.data.len() {
        if keymap.data[i].request == request {
            let key = get_key_name(&keymap.data[i].key, false);

            if key.is_empty() {
                i += 1;
                continue;
            }

            if !visitor(group, keymap, request, &key, req_info, run_req) {
                return false;
            }

            if group.is_some() {
                state.group = group;
            }
            group = None;
        }
        i += 1;
    }

    true
}

fn foreach_key_request(
    state: &mut KeyVisitorState,
    visitor: KeyVisitorFn<'_>,
    req_info: &'static RequestInfo,
    group: &'static str,
) -> bool {
    if req_info.request == REQ_NONE {
        return true;
    }

    foreach_key_visit(state, visitor, group, req_info.request, Some(req_info), None)
}

fn foreach_key_run_request(state: &mut KeyVisitorState, visitor: KeyVisitorFn<'_>, internal: bool, toggles: bool) -> bool {
    let keymap = state.keymap;
    let group = if !internal {
        "External commands:"
    } else if toggles {
        "Option toggling:"
    } else {
        "Internal commands:"
    };
    let mut request = Request(REQ_RUN_REQUESTS.0 + 1);

    loop {
        let Some(req) = get_run_request(request) else {
            break;
        };
        let req: &'static RunRequest = detach(req);
        let current = request;

        request = Request(request.0 + 1);

        if req.flags.internal != internal || req.keymap != keymap || get_keys(keymap, current, true).is_empty() {
            continue;
        }

        if toggles != (strcmp(req.argv.first().map_or(b"" as &[u8], |arg| arg), b"toggle") == 0) {
            continue;
        }

        if !foreach_key_visit(state, visitor, group, current, None, Some(req)) {
            return false;
        }
    }

    true
}

pub fn foreach_key(visitor: KeyVisitorFn<'_>, combine_keys: bool) -> bool {
    for i in 0..KEYMAPS_SIZE {
        let mut state = KeyVisitorState { keymap: keymap_at(i), combine_keys, group: None };

        if !foreach_request(&mut |req_info, group| foreach_key_request(&mut state, visitor, req_info, group))
            || !foreach_key_run_request(&mut state, visitor, true, true)
            || !foreach_key_run_request(&mut state, visitor, true, false)
            || !foreach_key_run_request(&mut state, visitor, false, false)
        {
            return false;
        }
    }

    true
}
