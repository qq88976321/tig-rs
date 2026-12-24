//! util.c / util.h — global-state cell, error handling, git data formatters.

use std::cell::UnsafeCell;

use crate::string::{format_buffer, BString};
use crate::tig::SIZEOF_STR;
use crate::types::{Author, Date, FileSize, StatusLabel};

/*
 * Global state.
 */

/// Single-threaded global state cell (tig is single-threaded and built on globals).
///
/// ```ignore
/// static COUNTER: Global<u32> = Global::new(0);
/// *COUNTER.get() += 1;
/// ```
///
/// **Rule:** never keep a reference obtained from a global alive across a call that may reach
/// the same data; re-fetch after the call.
#[repr(transparent)]
pub struct Global<T>(UnsafeCell<T>);

// SAFETY: the program is single-threaded (signal handlers only touch atomics/libc).
unsafe impl<T> Sync for Global<T> {}

impl<T> Global<T> {
    #[inline]
    pub const fn new(value: T) -> Global<T> {
        Global(UnsafeCell::new(value))
    }

    /// Mutable access to the global.
    #[inline(always)]
    #[allow(clippy::mut_from_ref)]
    pub fn get(&'static self) -> &'static mut T {
        unsafe { &mut *self.0.get() }
    }

    #[inline(always)]
    pub fn as_ptr(&self) -> *mut T {
        self.0.get()
    }

    /// Replace the value, returning the old one.
    #[inline]
    pub fn replace(&'static self, value: T) -> T {
        std::mem::replace(self.get(), value)
    }
}

/// Detach a reference from its borrow: the Rust spelling of "a C pointer into long-lived
/// data".  Used to hand out references into view/global stores (`ViewColumnData`, static
/// result buffers).  The caller promises the data is not freed or moved while the reference
/// is in use — the same contract the C pointers had.
#[inline(always)]
pub fn detach<T: ?Sized>(r: &T) -> &'static T {
    unsafe { &*(r as *const T) }
}

/// Mutable variant of [`detach`].
#[inline(always)]
pub fn detach_mut<T: ?Sized>(r: &mut T) -> &'static mut T {
    unsafe { &mut *(r as *mut T) }
}

/*
 * Error handling.
 */

/// `enum status_code` (`STATUS_CODE_INFO`).  The variants are re-exported, so C names work
/// unchanged: `return ERROR_OUT_OF_MEMORY;`, `code != SUCCESS`.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(i32)]
pub enum StatusCode {
    SUCCESS,
    ERROR_CUSTOM_MESSAGE,
    ERROR_NO_OPTION_VALUE,
    ERROR_OUT_OF_MEMORY,
    ERROR_FILE_DOES_NOT_EXIST,
    ERROR_UNMATCHED_QUOTATION,
}
pub use StatusCode::*;

static STATUS_MESSAGES: [&str; 6] = [
    "Success",
    "", /* CUSTOM_MESSAGE: NULL in C, never indexed */
    "No option value",
    "Out of memory",
    "File does not exist",
    "Unmatched quotation",
];

static STATUS_CUSTOM_MESSAGE: Global<BString> = Global::new(Vec::new());
static STATUS_SUCCESS_MESSAGE: Global<bool> = Global::new(false);

/// C `get_status_message(code)`.  For `SUCCESS` this returns (and consumes) the message of
/// the last [`success!`], else `""`.  The slice for custom messages points into a static
/// buffer that the next `error!`/`success!` overwrites.
pub fn get_status_message(code: StatusCode) -> &'static [u8] {
    if code == SUCCESS {
        let message: &'static [u8] = if *STATUS_SUCCESS_MESSAGE.get() { STATUS_CUSTOM_MESSAGE.get() } else { b"" };
        *STATUS_SUCCESS_MESSAGE.get() = false;
        return message;
    }
    if code == ERROR_CUSTOM_MESSAGE {
        return STATUS_CUSTOM_MESSAGE.get();
    }
    STATUS_MESSAGES[code as usize].as_bytes()
}

/// C `error(fmt, ...)` with the message already formatted; use the [`error!`] macro.
/// Stores the message (truncated to `SIZEOF_STR` with `...` like C) and returns
/// `ERROR_CUSTOM_MESSAGE`.
pub fn error(msg: &[u8]) -> StatusCode {
    let buf = STATUS_CUSTOM_MESSAGE.get();
    buf.clear();
    buf.extend_from_slice(msg);
    format_buffer(buf, SIZEOF_STR, true);
    *STATUS_SUCCESS_MESSAGE.get() = false;
    ERROR_CUSTOM_MESSAGE
}

/// C `success(fmt, ...)` with the message already formatted; use the [`success!`] macro.
pub fn success(msg: &[u8]) -> StatusCode {
    let buf = STATUS_CUSTOM_MESSAGE.get();
    buf.clear();
    buf.extend_from_slice(msg);
    format_buffer(buf, SIZEOF_STR, true);
    *STATUS_SUCCESS_MESSAGE.get() = true;
    SUCCESS
}

/// Write raw bytes to stderr (unbuffered, like C's stderr).
pub fn eputs(bytes: &[u8]) {
    use std::io::Write;
    let _ = std::io::stderr().write_all(bytes);
}

/// Write raw bytes to stdout and flush (C `printf` + exit paths).
pub fn oputs(bytes: &[u8]) {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = out.write_all(bytes);
    let _ = out.flush();
}

/// C `warn(fmt, ...)` with the message already formatted; use the [`warn!`] macro.
pub fn warn(msg: &[u8]) {
    let mut out = Vec::with_capacity(msg.len() + 16);
    out.extend_from_slice(b"tig warning: ");
    out.extend_from_slice(msg);
    out.push(b'\n');
    eputs(&out);
}

/// `die_fn die_callback`: set by `init_tty()` to `done_display` so that dying restores the
/// terminal first.
pub static DIE_CALLBACK: Global<Option<fn()>> = Global::new(None);

/// C `die(fmt, ...)` with the message already formatted; use the [`die!`] macro.
/// Runs [`DIE_CALLBACK`] (terminal restore), prints `tig: <msg>` to stderr and exits with
/// status 1 through `exit(3)` (so `atexit` handlers run, like C).
pub fn die(msg: &[u8]) -> ! {
    if let Some(callback) = *DIE_CALLBACK.get() {
        callback();
    }
    let mut out = Vec::with_capacity(msg.len() + 8);
    out.extend_from_slice(b"tig: ");
    out.extend_from_slice(msg);
    out.push(b'\n');
    eputs(&out);
    std::process::exit(1);
}

#[inline]
pub fn count_digits(mut i: u64) -> i32 {
    if i == 0 {
        return 1;
    }
    let mut digits = 0;
    while i != 0 {
        i /= 10;
        digits += 1;
    }
    digits
}

#[inline]
pub fn apply_step(step: f64, value: i32) -> i32 {
    if step >= 1.0 {
        return step as i32;
    }
    let value = (value as f64 * step) as i32;
    if value != 0 {
        value
    } else {
        1
    }
}

/*
 * Git data formatters.
 */

/// `struct time`.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Time {
    pub sec: libc::time_t,
    pub tz: i32,
}

/// `struct ident`.  Idents are interned by `parse::get_author()` and live forever, so they
/// are passed around as `&'static Ident` (C: `const struct ident *`).
#[derive(Debug, PartialEq, Eq)]
pub struct Ident {
    pub key: &'static [u8],
    pub name: &'static [u8],
    pub email: &'static [u8],
}

/// `const struct ident unknown_ident`.
pub static UNKNOWN_IDENT: Ident = Ident {
    key: b"not.committed.yetNot Committed Yet",
    name: b"Not Committed Yet",
    email: b"not.committed.yet",
};

#[inline]
pub fn unknown_ident() -> &'static Ident {
    &UNKNOWN_IDENT
}

/// C `time_now(&timeval, &tz)`; honours `TEST_TIME_NOW`.  0 on success, -1 on failure.
pub fn time_now(timeval: &mut libc::timeval, tz: Option<&mut libc::timezone>) -> i32 {
    todo!("time_now")
}

pub fn timecmp(t1: &Time, t2: &Time) -> i32 {
    todo!("timecmp")
}

pub fn ident_compare(i1: Option<&Ident>, i2: Option<&Ident>) -> i32 {
    todo!("ident_compare")
}

/// C `mkdate()`.  Returns `""` where C returns `""` or `NULL`.  The slice points into a
/// static buffer overwritten by the next call (allocation free, like C).
pub fn mkdate(time: Option<&Time>, date: Date, local: bool, custom_format: Option<&[u8]>) -> &'static [u8] {
    todo!("mkdate")
}

/// C `mkfilesize()`; static result buffer.
pub fn mkfilesize(size: u64, format: FileSize) -> &'static [u8] {
    todo!("mkfilesize")
}

/// C `mkauthor()`; static result buffer (or the ident's own strings).
pub fn mkauthor(ident: Option<&'static Ident>, cols: i32, author: Author) -> &'static [u8] {
    todo!("mkauthor")
}

/// C `mkmode()`.
pub fn mkmode(mode: libc::mode_t) -> &'static str {
    todo!("mkmode")
}

/// C `mkstatus()`; static result buffer for unknown status characters.
pub fn mkstatus(status: u8, label: StatusLabel) -> &'static [u8] {
    todo!("mkstatus")
}

/// `author_trim(cols)`.
#[inline]
pub fn author_trim(cols: i32) -> bool {
    cols == 0 || cols > 10
}

/// `S_ISGITLINK(mode)`.
#[inline]
pub fn s_isgitlink(mode: libc::mode_t) -> bool {
    (mode & libc::S_IFMT) == 0o160000
}

/*
 * Allocation helper.
 *
 * `chunk_allocator()` / `DEFINE_ALLOCATOR()` have no Rust counterpart: use `Vec`.
 */

/// C `sigsegv_handler` (only installed under `DEBUG`; kept for API completeness).
pub extern "C" fn sigsegv_handler(sig: libc::c_int) {
    let _ = sig;
    unsafe { libc::abort() }
}
