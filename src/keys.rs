//! keys.c / keys.h — keymaps, key bindings, run requests.

use std::ops::{Deref, DerefMut};

use crate::argv::Argv;
use crate::request::{Request, RequestInfo};
use crate::string::BString;
use crate::util::StatusCode;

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

/// C `get_keymap(name, namelen)`: NB matches by `strncasecmp(keymap.name, name, namelen)`,
/// i.e. `name` may be a prefix.  Keymaps: `generic`, `search`, then one per view in
/// `VIEW_INFO` order.
pub fn get_keymap(name: &[u8]) -> Option<KeymapRef> {
    todo!("get_keymap")
}

pub fn update_keymap_visibility(name: &[u8]) -> bool {
    todo!("update_keymap_visibility")
}

/// C `get_key_name(key, keys, quote_comma)` (C: static buffer; here an owned copy).
pub fn get_key_name(key: &[Key], quote_comma: bool) -> BString {
    todo!("get_key_name")
}

/// C `get_key_value(&name, &key)`: parse one key from the front of `*name` and advance it.
pub fn get_key_value(name: &mut &[u8], key: &mut Key) -> StatusCode {
    todo!("get_key_value")
}

/// Looks for a key binding first in the given map, then in the generic map, and
/// lastly in the default keybindings.  `matches` (C: `int *matches`, may be NULL) counts
/// bindings that have `key` as a proper prefix.
pub fn get_keybinding(keymap: KeymapRef, key: &[Key], matches: Option<&mut i32>) -> Request {
    todo!("get_keybinding")
}

pub fn add_keybinding(table: KeymapRef, request: Request, key: &[Key]) -> StatusCode {
    todo!("add_keybinding")
}

/// C `get_keys(keymap, request, all)` (C: static buffer; here an owned copy).
pub fn get_keys(keymap: KeymapRef, request: Request, all: bool) -> BString {
    todo!("get_keys")
}

/// `get_view_key(view, request)`.  The view's keymap must have been set (`load_view()`).
#[inline]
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
}

/// C `get_run_request(request)`: `None` unless `request` is a run request id
/// (`REQ_RUN_REQUESTS + 1 + index`).
pub fn get_run_request(request: Request) -> Option<&'static mut RunRequest> {
    todo!("get_run_request")
}

pub fn add_run_request<S: AsRef<[u8]>>(keymap: KeymapRef, key: &[Key], argv: &[S]) -> StatusCode {
    todo!("add_run_request")
}

/// C `parse_run_request_flags(flags, argv)`: parse the `!@?<+>` flag prefix of `argv[0]`.
/// C advances `argv[0]` past the flags in place; here the number of flag bytes consumed is
/// stored in `skip` (the command is `&argv[0][skip..]`).
pub fn parse_run_request_flags<S: AsRef<[u8]>>(flags: &mut RunRequestFlags, argv: &[S], skip: &mut usize) -> StatusCode {
    todo!("parse_run_request_flags")
}

/// C `format_run_request_flags(req)` (C: static buffer).
pub fn format_run_request_flags(req: &RunRequest) -> BString {
    todo!("format_run_request_flags")
}

/// `key_visitor_fn` minus the `void *data` (capture it): `(group, keymap, request, key,
/// req_info, run_req) -> bool`.  `group` is `None` when it is the same as for the previous
/// visit; `key` is the formatted key name(s).
pub type KeyVisitorFn<'a> =
    &'a mut dyn FnMut(Option<&'static str>, KeymapRef, Request, &[u8], Option<&'static RequestInfo>, Option<&RunRequest>) -> bool;

pub fn foreach_key(visitor: KeyVisitorFn<'_>, combine_keys: bool) -> bool {
    todo!("foreach_key")
}
