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

//! util.c / util.h — global-state cell, error handling, git data formatters.

use std::cell::UnsafeCell;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use crate::string::{atoi, cstr, format_buffer, getenv, ispunct, isspace, strchr, strcmp, strstr, utf8_char_length, BString};
use crate::tig::SIZEOF_STR;
use crate::types::{Author, Date, FileSize, StatusLabel};

/// The directory of tig-rs below an XDG base directory, given the value of its variable and
/// where it is in the home directory by default.  The specification asks to ignore relative
/// paths.
pub fn xdg_directory(xdg_value: Option<&[u8]>, home: Option<&[u8]>, default: &str) -> Option<PathBuf> {
    let absolute_path = |value: &[u8]| Some(PathBuf::from(OsStr::from_bytes(value))).filter(|path| path.is_absolute());
    let base = xdg_value.and_then(absolute_path).or_else(|| Some(home.and_then(absolute_path)?.join(default)))?;

    Some(base.join("tig-rs"))
}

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

/// The out-of-line body of [`error!`]: format, then [`error`].  Errors are the exception, so
/// each use costs its caller one call instead of the inlined formatting sequence.
#[cold]
#[inline(never)]
pub fn error_format(fmt: &[u8], args: &[crate::string::Arg<'_>]) -> StatusCode {
    let mut msg = Vec::new();

    crate::string::bprintf(&mut msg, fmt, args);
    error(&msg)
}

/// The out-of-line body of [`warn!`].
#[cold]
#[inline(never)]
pub fn warn_format(fmt: &[u8], args: &[crate::string::Arg<'_>]) {
    let mut msg = Vec::new();

    crate::string::bprintf(&mut msg, fmt, args);
    warn(&msg)
}

/// The out-of-line body of [`die!`].
#[cold]
#[inline(never)]
pub fn die_format(fmt: &[u8], args: &[crate::string::Arg<'_>]) -> ! {
    let mut msg = Vec::new();

    crate::string::bprintf(&mut msg, fmt, args);
    die(&msg)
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
    out.extend_from_slice(b"tig-rs warning: ");
    out.extend_from_slice(msg);
    out.push(b'\n');
    eputs(&out);
}

/// `die_fn die_callback`: set by `init_tty()` to `done_display` so that dying restores the
/// terminal first.
pub static DIE_CALLBACK: Global<Option<fn()>> = Global::new(None);

/// C `die(fmt, ...)` with the message already formatted; use the [`die!`] macro.
/// Runs [`DIE_CALLBACK`] (terminal restore), prints `tig-rs: <msg>` to stderr and exits with
/// status 1 through `exit(3)` (so `atexit` handlers run, like C).
pub fn die(msg: &[u8]) -> ! {
    if let Some(callback) = *DIE_CALLBACK.get() {
        callback();
    }
    let mut out = Vec::with_capacity(msg.len() + 8);
    out.extend_from_slice(b"tig-rs: ");
    out.extend_from_slice(msg);
    out.push(b'\n');
    eputs(&out);
    std::process::exit(1);
}

#[inline]
pub fn count_digits(i: u64) -> i32 {
    /* Compare with powers of ten instead of dividing (C: `do { i /= 10; } while (i)`). */
    let mut digits = 1;
    let mut limit: u64 = 10;

    while i >= limit {
        digits += 1;
        if digits == 20 {
            break;
        }
        limit *= 10;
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

/// `struct timezone` (the libc crate only has an opaque type for it on Linux).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct Timezone {
    /// Minutes west of Greenwich.
    pub tz_minuteswest: i32,
    /// Type of DST correction.
    pub tz_dsttime: i32,
}

/// C `time_now(&timeval, &tz)`; honours `TEST_TIME_NOW`.  0 on success, -1 on failure.
pub fn time_now(timeval: &mut libc::timeval, tz: Option<&mut Timezone>) -> i32 {
    static CHECK_ENV: Global<bool> = Global::new(true);

    if *CHECK_ENV.get() {
        if let Some(time) = getenv("TEST_TIME_NOW") {
            timeval.tv_sec = 0;
            timeval.tv_usec = 0;
            if let Some(tz) = tz {
                *tz = Timezone::default();
            }
            timeval.tv_sec = atoi(time) as libc::time_t;
            return 0;
        }

        *CHECK_ENV.get() = false;
    }

    if unsafe { libc::gettimeofday(timeval, std::ptr::null_mut()) } == -1 {
        return -1;
    }

    if let Some(tz) = tz {
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };

        *tz = Timezone::default();
        unsafe {
            libc::gmtime_r(&timeval.tv_sec, &mut tm);
            tm.tm_isdst = -1;
            tz.tz_minuteswest = ((libc::mktime(&mut tm) - timeval.tv_sec) / 60) as i32;
        }
    }

    0
}

pub fn timecmp(t1: &Time, t2: &Time) -> i32 {
    (t1.sec.wrapping_add(t1.tz as i64)).wrapping_sub(t2.sec.wrapping_add(t2.tz as i64)) as i32
}

struct Reldate {
    name: &'static str,
    compact_symbol: u8,
    in_seconds: i32,
    interval: i32,
}

static RELDATE: [Reldate; 7] = [
    Reldate { name: "second", compact_symbol: b's', in_seconds: 1, interval: 60 * 2 },
    Reldate { name: "minute", compact_symbol: b'm', in_seconds: 60, interval: 60 * 60 * 2 },
    Reldate { name: "hour", compact_symbol: b'h', in_seconds: 60 * 60, interval: 60 * 60 * 24 * 2 },
    Reldate { name: "day", compact_symbol: b'D', in_seconds: 60 * 60 * 24, interval: 60 * 60 * 24 * 7 * 2 },
    Reldate { name: "week", compact_symbol: b'W', in_seconds: 60 * 60 * 24 * 7, interval: 60 * 60 * 24 * 7 * 5 },
    Reldate { name: "month", compact_symbol: b'M', in_seconds: 60 * 60 * 24 * 30, interval: 60 * 60 * 24 * 365 },
    Reldate { name: "year", compact_symbol: b'Y', in_seconds: 60 * 60 * 24 * 365, interval: 0 },
];

/// The `static char buf[SIZEOF_STR]` of `mkdate()`: contents and length.
struct DateBuf {
    buf: [u8; SIZEOF_STR],
    /// NUL-terminated copy of the strftime format (C `format_buf` / the format itself).
    format: BString,
    /// Scratch for the relative date text.
    text: BString,
}

static DATE_BUF: Global<DateBuf> = Global::new(DateBuf { buf: [0; SIZEOF_STR], format: Vec::new(), text: Vec::new() });

#[inline(never)]
fn get_relative_date(time: &Time, compact: bool) -> &'static [u8] {
    let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
    let timestamp: libc::time_t = time.sec.wrapping_add(time.tz as libc::time_t);

    if time_now(&mut now, None) != 0 {
        return b"";
    }

    let mut seconds: i64 = unsafe {
        if now.tv_sec < timestamp {
            libc::difftime(timestamp, now.tv_sec) as i64
        } else {
            libc::difftime(now.tv_sec, timestamp) as i64
        }
    };

    for reldate in RELDATE.iter() {
        if seconds >= reldate.interval as i64 && reldate.interval != 0 {
            continue;
        }

        seconds /= reldate.in_seconds as i64;

        /* C: string_nformat(buf, buflen, NULL, ...) cannot fail and the text is far shorter
         * than the buffer. */
        let buf = &mut DATE_BUF.get().text;
        buf.clear();
        if compact {
            bwrite!(*buf, "%s%lld%c", if now.tv_sec >= timestamp { "" } else { "-" }, seconds, reldate.compact_symbol);
        } else {
            bwrite!(
                *buf,
                "%lld %s%s %s",
                seconds,
                reldate.name,
                if seconds > 1 { "s" } else { "" },
                if now.tv_sec >= timestamp { "ago" } else { "ahead" }
            );
        }
        buf.truncate(SIZEOF_STR - 1);

        return detach(buf.as_slice());
    }

    b""
}

/// The five bytes C `mkdate()` inserts for `%z`/`%Z` when not showing local time.
#[inline]
fn mkdate_timezone(time_tz: i32) -> [u8; 5] {
    /* ABS(INT_MIN) stays negative in C as well. */
    let tz = if time_tz < 0 { time_tz.wrapping_neg() } else { time_tz };

    [
        if time_tz > 0 { b'-' } else { b'+' },
        (b'0' as i32 + (tz / 60 / 60 / 10)) as u8,
        (b'0' as i32 + (tz / 60 / 60 % 10)) as u8,
        (b'0' as i32 + (tz / 60 % 60 / 10)) as u8,
        (b'0' as i32 + (tz / 60 % 60 % 10)) as u8,
    ]
}

/// Seconds of 9999-12-31 23:59:59 UTC: the last moment with a four digit year.
const MKDATE_FAST_MAX: i64 = 253402300799;

/// `gmtime_r()` + `strftime("%Y-%m-%d %H:%M ")` + timezone for `0 <= sec <= MKDATE_FAST_MAX`,
/// i.e. years 1970..=9999, where the output of strftime does not depend on the locale or
/// libc details (four digit year, two digit fields).  Byte-identical to the general code in
/// `mkdate()` (see the unit test) at a fraction of the cost; this runs for every loaded
/// commit (`view_column_info_update`).
fn mkdate_default_utc(time: &Time, buf: &mut [u8; SIZEOF_STR]) -> usize {
    let sec = time.sec;
    let days = sec / 86400;
    let rem = (sec % 86400) as u32;

    /* Civil from days (proleptic Gregorian calendar), days >= 0. */
    let z = days + 719468;
    let era = z / 146097;
    let doe = (z - era * 146097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (yoe as i64 + era * 400) as u32 + (month <= 2) as u32;
    let hour = rem / 3600;
    let min = rem / 60 % 60;

    #[inline(always)]
    fn two(out: &mut [u8], value: u32) {
        out[0] = b'0' + (value / 10) as u8;
        out[1] = b'0' + (value % 10) as u8;
    }

    let out = &mut buf[..22];
    two(&mut out[0..2], year / 100);
    two(&mut out[2..4], year % 100);
    out[4] = b'-';
    two(&mut out[5..7], month);
    out[7] = b'-';
    two(&mut out[8..10], day);
    out[10] = b' ';
    two(&mut out[11..13], hour);
    out[13] = b':';
    two(&mut out[14..16], min);
    out[16] = b' ';
    out[17..22].copy_from_slice(&mkdate_timezone(time.tz));
    22
}

/// C `mkdate()`.  Returns `""` where C returns `""` or `NULL`.  The slice points into a
/// static buffer overwritten by the next call (allocation free, like C).
pub fn mkdate(time: Option<&Time>, date: Date, local: bool, custom_format: Option<&[u8]>) -> &'static [u8] {
    let time = match time {
        Some(time) if date != Date::NO && time.sec != 0 => time,
        _ => return b"",
    };

    if date == Date::RELATIVE || date == Date::RELATIVE_COMPACT {
        return get_relative_date(time, date == Date::RELATIVE_COMPACT);
    }

    let state = DATE_BUF.get();
    let custom_format = if date == Date::CUSTOM { custom_format } else { None };

    if custom_format.is_none() && !local && (0..=MKDATE_FAST_MAX).contains(&time.sec) {
        let len = mkdate_default_utc(time, &mut state.buf);
        return detach(&state.buf[..len]);
    }

    let len = mkdate_strftime(time, local, custom_format, state);
    detach(&state.buf[..len])
}

/// The general part of C `mkdate()`: libc `gmtime_r`/`localtime_r` + `strftime`.  Returns
/// the length of the text in `state.buf`, 0 where C returns NULL.
#[inline(never)]
fn mkdate_strftime(time: &Time, local: bool, custom_format: Option<&[u8]>, state: &mut DateBuf) -> usize {
    let format: &[u8] = match custom_format {
        Some(custom_format) => cstr(custom_format),
        None if local => b"%Y-%m-%d %H:%M",
        None => b"%Y-%m-%d %H:%M %z",
    };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let buf = &mut state.buf;

    let tz_fmt = strstr(format, b"%z").is_some() || strstr(format, b"%Z").is_some();

    unsafe {
        if local {
            let timestamp: libc::time_t = time.sec.wrapping_add(time.tz as libc::time_t);

            libc::localtime_r(&timestamp, &mut tm);
        } else {
            libc::gmtime_r(&time.sec, &mut tm);
        }
    }

    if local || !tz_fmt {
        let format_buf = &mut state.format;

        format_buf.clear();
        format_buf.extend_from_slice(format);
        format_buf.push(0);
        return unsafe {
            libc::strftime(buf.as_mut_ptr() as *mut libc::c_char, buf.len(), format_buf.as_ptr() as *const libc::c_char, &tm)
        };
    }

    {
        let format_buf = &mut state.format;
        let mut format_pos = 0usize;
        let mut buf_pos = 0usize;
        let mut buf_size = buf.len();
        let tz = mkdate_timezone(time.tz);

        /* string_ncopy(format_buf, format, strlen(format)) into char[SIZEOF_STR] */
        format_buf.clear();
        format_buf.extend_from_slice(&format[..format.len().min(SIZEOF_STR - 1)]);
        format_buf.push(0);
        let format_len = format_buf.len() - 1;

        while format_buf[format_pos] != 0 {
            let rest = &format_buf[format_pos..format_len];
            let z_pos = strstr(rest, b"%z");
            let big_z_pos = strstr(rest, b"%Z");
            let tz_pos = match (z_pos, big_z_pos) {
                (Some(z), Some(big_z)) => Some(z.min(big_z)),
                (z, big_z) => z.or(big_z),
            }
            .map(|pos| pos + format_pos);

            if let Some(tz_pos) = tz_pos {
                format_buf[tz_pos] = 0;
            }

            let time_len = unsafe {
                libc::strftime(
                    buf.as_mut_ptr().add(buf_pos) as *mut libc::c_char,
                    buf_size,
                    format_buf.as_ptr().add(format_pos) as *const libc::c_char,
                    &tm,
                )
            };
            if time_len == 0 {
                return 0;
            }

            buf_pos += time_len;
            buf_size -= time_len;

            let tz_pos = match tz_pos {
                Some(tz_pos) => tz_pos,
                None => break,
            };

            /* Skip the %z format flag and insert the timezone. */
            format_pos = tz_pos + 2;

            if buf_size < 5 {
                return 0;
            }

            buf[buf_pos..buf_pos + 5].copy_from_slice(&tz);
            /* C: buf_pos[5] = 0 (which may be one past the end of buf when buf_size == 5). */

            buf_pos += 5;
            buf_size -= 5;
        }

        buf_pos
    }
}

/// C `mkfilesize()`; static result buffer.
pub fn mkfilesize(size: u64, format: FileSize) -> &'static [u8] {
    static BUF: Global<[u8; 64 + 1]> = Global::new([0; 64 + 1]);
    static RELSIZE: [u8; 6] = [b'B', b'K', b'M', b'G', b'T', b'P'];
    let buf = BUF.get();
    let mut size = size;

    if format == FileSize::NO {
        return b"";
    }

    if format == FileSize::UNITS {
        let mut fmt = c"%.0f%c";
        let mut rsize = size as f64;

        for i in 0..RELSIZE.len() {
            if rsize > 1024.0 && i + 1 < RELSIZE.len() {
                rsize /= 1024.0;
                continue;
            }

            size = (rsize * 10.0) as u64;
            if !size.is_multiple_of(10) {
                fmt = c"%.1f%c";
            }

            /* libc does the floating point formatting, exactly like C. */
            let len = unsafe {
                libc::snprintf(buf.as_mut_ptr() as *mut libc::c_char, buf.len(), fmt.as_ptr(), rsize, RELSIZE[i] as libc::c_int)
            };
            return if len < 0 || len as usize >= buf.len() { b"" } else { detach(&buf[..len as usize]) };
        }
    }

    let len = unsafe {
        libc::snprintf(buf.as_mut_ptr() as *mut libc::c_char, buf.len(), c"%lu".as_ptr(), size as libc::c_ulong)
    };
    detach(&buf[..len as usize])
}

pub fn ident_compare(i1: Option<&Ident>, i2: Option<&Ident>) -> i32 {
    match (i1, i2) {
        /* Names are never NULL in the port. */
        (Some(i1), Some(i2)) => strcmp(i1.name, i2.name),
        (i1, i2) => i1.is_some() as i32 - i2.is_some() as i32,
    }
}

#[inline]
fn is_initial_sep(c: u8) -> bool {
    isspace(c) || ispunct(c) || c == b'@' || c == b'-'
}

#[inline(never)]
fn get_author_initials(author: &[u8]) -> &'static [u8] {
    static INITIALS: Global<[u8; 256]> = Global::new([0; 256]);
    let initials = INITIALS.get();
    let author = cstr(author);
    let end = author.len();
    /* C reads the bytes of a multi-byte character without checking for the end of the
     * string; what lies behind the terminating NUL never becomes part of the result, so
     * reading NULs instead is equivalent. */
    let at = |pos: usize| if pos < end { author[pos] } else { 0 };
    let mut author_pos = 0usize;
    let mut pos = 0usize;

    initials.fill(0);
    while author_pos < end {
        while author_pos < end && is_initial_sep(author[author_pos]) {
            author_pos += 1;
        }

        let mut bytes = utf8_char_length(&author[author_pos..]) as usize;
        if bytes >= initials.len() - 1 - pos {
            break;
        }
        while bytes > 0 {
            initials[pos] = at(author_pos);
            pos += 1;
            author_pos += 1;
            bytes -= 1;
        }

        let mut i = pos;
        while author_pos < end && !is_initial_sep(author[author_pos]) {
            bytes = utf8_char_length(&author[author_pos..]) as usize;
            if bytes >= initials.len() - 1 - i {
                while author_pos < end && !is_initial_sep(author[author_pos]) {
                    author_pos += 1;
                }
                break;
            }
            while bytes > 0 {
                initials[i] = at(author_pos);
                i += 1;
                author_pos += 1;
                bytes -= 1;
            }
        }

        initials[i] = 0;
    }

    detach(cstr(&initials[..]))
}

fn get_email_user(email: &'static [u8]) -> &'static [u8] {
    /* C formats "%.*s" into a static char[SIZEOF_STR + 1]: the part in front of the '@',
     * at most SIZEOF_STR bytes.  No copy needed: idents live forever. */
    let email = cstr(email);
    let length = strchr(email, b'@').unwrap_or(email.len());

    &email[..length.min(SIZEOF_STR)]
}

/// C `mkauthor()`; static result buffer (or the ident's own strings).
pub fn mkauthor(ident: Option<&'static Ident>, cols: i32, author: Author) -> &'static [u8] {
    let trim = author_trim(cols);
    let abbreviate = author == Author::ABBREVIATED || !trim;

    let ident = match ident {
        Some(ident) if author != Author::NO => ident,
        _ => return b"",
    };
    if author == Author::EMAIL {
        return ident.email;
    }
    if author == Author::EMAIL_USER {
        return get_email_user(ident.email);
    }
    if abbreviate {
        return get_author_initials(ident.name);
    }
    ident.name
}

/// C `mkmode()`.
pub fn mkmode(mode: libc::mode_t) -> &'static str {
    let fmt = mode & libc::S_IFMT;

    if fmt == libc::S_IFDIR {
        "drwxr-xr-x"
    } else if fmt == libc::S_IFLNK {
        "lrwxrwxrwx"
    } else if s_isgitlink(mode) {
        "m---------"
    } else if fmt == libc::S_IFREG && mode & libc::S_IXUSR != 0 {
        "-rwxr-xr-x"
    } else if fmt == libc::S_IFREG {
        "-rw-r--r--"
    } else {
        "----------"
    }
}

/// C `mkstatus()`; static result buffer for unknown status characters.
pub fn mkstatus(status: u8, label: StatusLabel) -> &'static [u8] {
    static DEFAULT_LABEL: Global<[u8; 1]> = Global::new([b'?']);
    static LABELS: [[&str; 2]; 8] = [
        ["!", "ignored"],
        ["?", "untracked"],
        ["A", "added"],
        ["C", "copied"],
        ["D", "deleted"],
        ["M", "modified"],
        ["R", "renamed"],
        ["U", "unmerged"],
    ];

    if label == StatusLabel::NO {
        return b"";
    }

    for labels in LABELS.iter() {
        if status == labels[0].as_bytes()[0] {
            if label == StatusLabel::LONG {
                return labels[1].as_bytes();
            } else {
                return labels[0].as_bytes();
            }
        }
    }

    let default_label = DEFAULT_LABEL.get();
    default_label[0] = status;
    /* A NUL status gives the empty C string. */
    detach(cstr(&default_label[..]))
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

#[cfg(test)]
mod count_digits_tests {
    use super::count_digits;

    #[test]
    fn count_digits_matches_division() {
        let mut values = vec![0u64, 1, 9, u64::MAX, u64::MAX - 1];
        let mut power = 1u64;
        for _ in 0..19 {
            power *= 10;
            values.extend([power - 1, power, power + 1]);
        }
        for value in values {
            let mut i = value;
            let mut digits = 0;
            loop {
                i /= 10;
                digits += 1;
                if i == 0 {
                    break;
                }
            }
            assert_eq!(count_digits(value), digits, "{value}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_directories() {
        let directory = |xdg: Option<&str>, home: Option<&str>| xdg_directory(xdg.map(str::as_bytes), home.map(str::as_bytes), ".cache");

        assert_eq!(directory(Some("/xdg"), Some("/home/me")), Some("/xdg/tig-rs".into()));
        for unusable in [None, Some(""), Some("relative")] {
            assert_eq!(directory(unusable, Some("/home/me")), Some("/home/me/.cache/tig-rs".into()));
            assert_eq!(directory(unusable, unusable), None);
        }
    }
}
