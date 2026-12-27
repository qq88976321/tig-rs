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

//! string.c / string.h — byte strings, printf-style byte formatting, UTF-8 helpers.
//!
//! Text is bytes everywhere (see PORTING.md).  This module provides:
//!
//! * [`BString`] (`Vec<u8>`), [`Rev`] (41 byte commit id buffer, the `char id[SIZEOF_REV]` of C);
//! * [`bformat!`]/[`bwrite!`]: a byte-exact `printf` engine.  **Format strings are the C format
//!   strings, verbatim** (`%s %d %u %lu %zu %lld %c %x %o %f %%`, flags `-0+ #`, width and
//!   precision including `*`).  Arguments are anything implementing [`BArg`];
//! * the C fixed-buffer helpers (`string_ncopy`, `string_format!`, ...) operating on growable
//!   buffers but reproducing the observable truncation;
//! * C-locale `ctype.h` predicates on bytes;
//! * the Unicode helpers (bodies owned by the `base` group).

use crate::repo::{null_id, repo_sizeof_rev};
use crate::tig::SIZEOF_REV;
use crate::utf8data;

/// Owned byte string.  Never `String`: git output is not guaranteed to be UTF-8.
pub type BString = Vec<u8>;

/*
 * printf engine
 */

/// One formatting argument, as seen by the printf engine.
#[derive(Clone, Copy, Debug)]
pub enum Arg<'a> {
    /// `%s` material.  Like C, `%s` stops at the first NUL byte.
    Bytes(&'a [u8]),
    /// Signed integer and the size in bytes of its Rust type (for `%u`/`%x` of negatives).
    Int(i64, u8),
    /// Unsigned integer.
    Uint(u64),
    /// Floating point (`%f`).
    Float(f64),
    /// A Rust `char`; `%c` writes it UTF-8 encoded.
    Char(char),
    /// `None`: printed as `(null)` by `%s`, like glibc.
    Null,
}

/// Types usable as [`bformat!`] arguments.
pub trait BArg {
    fn barg(&self) -> Arg<'_>;
}

impl BArg for [u8] {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Bytes(self)
    }
}
impl<const N: usize> BArg for [u8; N] {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Bytes(self)
    }
}
impl BArg for Vec<u8> {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Bytes(self)
    }
}
impl BArg for str {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Bytes(self.as_bytes())
    }
}
impl BArg for String {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Bytes(self.as_bytes())
    }
}
impl BArg for bstr::BStr {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Bytes(self)
    }
}
impl BArg for std::ffi::CStr {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Bytes(self.to_bytes())
    }
}
impl BArg for Rev {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Bytes(self.as_bytes())
    }
}
impl<'b> BArg for std::borrow::Cow<'b, [u8]> {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Bytes(self)
    }
}
impl BArg for char {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Char(*self)
    }
}
impl BArg for bool {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Int(*self as i64, 4)
    }
}
impl BArg for f64 {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Float(*self)
    }
}
impl BArg for f32 {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        Arg::Float(*self as f64)
    }
}
macro_rules! impl_barg_int {
    ($($t:ty),*) => {$(
        impl BArg for $t {
            #[inline]
            fn barg(&self) -> Arg<'_> { Arg::Int(*self as i64, ::core::mem::size_of::<$t>() as u8) }
        }
    )*};
}
macro_rules! impl_barg_uint {
    ($($t:ty),*) => {$(
        impl BArg for $t {
            #[inline]
            fn barg(&self) -> Arg<'_> { Arg::Uint(*self as u64) }
        }
    )*};
}
impl_barg_int!(i8, i16, i32, i64, isize);
impl_barg_uint!(u8, u16, u32, u64, usize);
impl<T: BArg + ?Sized> BArg for &T {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        (**self).barg()
    }
}
impl<T: BArg + ?Sized> BArg for &mut T {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        (**self).barg()
    }
}
impl<T: BArg + ?Sized> BArg for Box<T> {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        (**self).barg()
    }
}
impl<T: BArg> BArg for Option<T> {
    #[inline]
    fn barg(&self) -> Arg<'_> {
        match self {
            Some(v) => v.barg(),
            None => Arg::Null,
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Spec {
    left: bool,
    zero: bool,
    plus: bool,
    space: bool,
    alt: bool,
    width: usize,
    precision: Option<usize>,
}

fn pad(out: &mut Vec<u8>, body: &[u8], spec: &Spec, zero_ok: bool, sign_len: usize) {
    let len = body.len();
    if spec.width <= len {
        out.extend_from_slice(body);
    } else if spec.left {
        out.extend_from_slice(body);
        out.resize(out.len() + (spec.width - len), b' ');
    } else if spec.zero && zero_ok {
        // Zero padding goes between the sign/prefix and the digits.
        out.extend_from_slice(&body[..sign_len]);
        out.resize(out.len() + (spec.width - len), b'0');
        out.extend_from_slice(&body[sign_len..]);
    } else {
        out.resize(out.len() + (spec.width - len), b' ');
        out.extend_from_slice(body);
    }
}

fn cstr_of(bytes: &[u8]) -> &[u8] {
    match memchr(bytes, 0) {
        Some(n) => &bytes[..n],
        None => bytes,
    }
}

fn arg_unsigned(arg: Arg<'_>) -> u64 {
    match arg {
        Arg::Uint(v) => v,
        Arg::Int(v, size) => match size {
            1 => v as u8 as u64,
            2 => v as u16 as u64,
            4 => v as u32 as u64,
            _ => v as u64,
        },
        Arg::Char(c) => c as u64,
        Arg::Float(f) => f as u64,
        Arg::Bytes(_) | Arg::Null => 0,
    }
}

fn arg_signed(arg: Arg<'_>) -> i64 {
    match arg {
        Arg::Int(v, _) => v,
        Arg::Uint(v) => v as i64,
        Arg::Char(c) => c as i64,
        Arg::Float(f) => f as i64,
        Arg::Bytes(_) | Arg::Null => 0,
    }
}

fn fmt_radix(mut v: u64, radix: u64, upper: bool, tmp: &mut [u8; 72]) -> usize {
    let digits: &[u8; 16] = if upper { b"0123456789ABCDEF" } else { b"0123456789abcdef" };
    let mut pos = tmp.len();
    if v == 0 {
        pos -= 1;
        tmp[pos] = b'0';
        return pos;
    }
    while v != 0 {
        pos -= 1;
        tmp[pos] = digits[(v % radix) as usize];
        v /= radix;
    }
    pos
}

fn fmt_integer(out: &mut Vec<u8>, spec: &Spec, negative: bool, magnitude: u64, radix: u64, upper: bool, signed: bool) {
    let mut tmp = [0u8; 72];
    let pos = fmt_radix(magnitude, radix, upper, &mut tmp);
    let mut digits: &[u8] = &tmp[pos..];
    if spec.precision == Some(0) && magnitude == 0 {
        digits = b"";
    }

    /* Sign or radix prefix. */
    let prefix: &[u8] = if signed {
        if negative {
            b"-"
        } else if spec.plus {
            b"+"
        } else if spec.space {
            b" "
        } else {
            b""
        }
    } else if spec.alt && magnitude != 0 && radix == 16 {
        if upper {
            b"0X"
        } else {
            b"0x"
        }
    } else {
        b""
    };

    /* Zeros demanded by the precision; `%#o` forces at least one leading zero. */
    let mut zeros = match spec.precision {
        Some(prec) if prec > digits.len() => prec - digits.len(),
        _ => 0,
    };
    if spec.alt && radix == 8 && zeros == 0 && digits.first() != Some(&b'0') {
        zeros = 1;
    }

    let len = prefix.len() + zeros + digits.len();
    let fill = spec.width.saturating_sub(len);
    /* C: the 0 flag is ignored when a precision is given or with the - flag. */
    let zero_fill = spec.zero && !spec.left && spec.precision.is_none();

    if fill > 0 && !spec.left && !zero_fill {
        out.resize(out.len() + fill, b' ');
    }
    out.extend_from_slice(prefix);
    if zero_fill {
        zeros += fill;
    }
    if zeros > 0 {
        out.resize(out.len() + zeros, b'0');
    }
    out.extend_from_slice(digits);
    if fill > 0 && spec.left {
        out.resize(out.len() + fill, b' ');
    }
}

/// The printf engine behind [`bwrite!`]/[`bformat!`]: appends the expansion of `fmt` to `out`.
///
/// Supported conversions: `%s %d %i %u %x %X %o %c %f %F %%`; flags `-`, `0`, `+`, space, `#`;
/// width and precision as digits or `*` (taken from the argument list); the length modifiers
/// `hh h l ll z j t L` are accepted and ignored (the Rust argument type decides).
/// `%s` accepts any argument (integers are printed in decimal) and stops at the first NUL of
/// a byte argument, like C.  `%c` writes one byte for integer arguments (including NUL) and
/// the UTF-8 encoding for `char` arguments.
pub fn bprintf(out: &mut Vec<u8>, fmt: &[u8], args: &[Arg<'_>]) {
    let mut next = 0usize;
    let mut take = |next: &mut usize| -> Arg<'_> {
        let arg = args.get(*next).copied().unwrap_or(Arg::Null);
        *next += 1;
        arg
    };
    let mut i = 0usize;
    let n = fmt.len();
    while i < n {
        // Copy the literal run up to the next '%'.
        let start = i;
        while i < n && fmt[i] != b'%' {
            i += 1;
        }
        if i > start {
            out.extend_from_slice(&fmt[start..i]);
        }
        if i >= n {
            break;
        }
        let conv_start = i;
        i += 1; // skip '%'
        let mut spec = Spec::default();
        // flags
        while i < n {
            match fmt[i] {
                b'-' => spec.left = true,
                b'0' => spec.zero = true,
                b'+' => spec.plus = true,
                b' ' => spec.space = true,
                b'#' => spec.alt = true,
                _ => break,
            }
            i += 1;
        }
        // width
        if i < n && fmt[i] == b'*' {
            let w = arg_signed(take(&mut next));
            if w < 0 {
                spec.left = true;
                spec.width = w.unsigned_abs() as usize;
            } else {
                spec.width = w as usize;
            }
            i += 1;
        } else {
            while i < n && fmt[i].is_ascii_digit() {
                spec.width = spec.width * 10 + (fmt[i] - b'0') as usize;
                i += 1;
            }
        }
        // precision
        if i < n && fmt[i] == b'.' {
            i += 1;
            if i < n && fmt[i] == b'*' {
                let p = arg_signed(take(&mut next));
                spec.precision = if p < 0 { None } else { Some(p as usize) };
                i += 1;
            } else {
                let mut p = 0usize;
                while i < n && fmt[i].is_ascii_digit() {
                    p = p * 10 + (fmt[i] - b'0') as usize;
                    i += 1;
                }
                spec.precision = Some(p);
            }
        }
        // length modifiers
        while i < n && matches!(fmt[i], b'h' | b'l' | b'z' | b'j' | b't' | b'L' | b'q') {
            i += 1;
        }
        if i >= n {
            // Dangling '%': emit verbatim.
            out.extend_from_slice(&fmt[conv_start..]);
            break;
        }
        let conv = fmt[i];
        i += 1;
        match conv {
            b'%' => out.push(b'%'),
            b's' => {
                let arg = take(&mut next);
                let mut tmp = [0u8; 72];
                let owned: Vec<u8>;
                let mut body: &[u8] = match arg {
                    Arg::Bytes(b) => cstr_of(b),
                    Arg::Null => b"(null)",
                    Arg::Int(v, _) => {
                        let pos = fmt_radix(v.unsigned_abs(), 10, false, &mut tmp);
                        if v < 0 {
                            owned = [b"-" as &[u8], &tmp[pos..]].concat();
                            &owned
                        } else {
                            &tmp[pos..]
                        }
                    }
                    Arg::Uint(v) => {
                        let pos = fmt_radix(v, 10, false, &mut tmp);
                        &tmp[pos..]
                    }
                    Arg::Char(c) => {
                        owned = c.encode_utf8(&mut [0u8; 4]).as_bytes().to_vec();
                        &owned
                    }
                    Arg::Float(f) => {
                        owned = format!("{}", f).into_bytes();
                        &owned
                    }
                };
                if let Some(prec) = spec.precision {
                    if body.len() > prec {
                        body = &body[..prec];
                    }
                }
                pad(out, body, &spec, false, 0);
            }
            b'd' | b'i' => match take(&mut next) {
                Arg::Bytes(b) => pad(out, cstr_of(b), &spec, false, 0),
                arg => {
                    let v = arg_signed(arg);
                    fmt_integer(out, &spec, v < 0, v.unsigned_abs(), 10, false, true);
                }
            },
            b'u' => fmt_integer(out, &spec, false, arg_unsigned(take(&mut next)), 10, false, false),
            b'x' => fmt_integer(out, &spec, false, arg_unsigned(take(&mut next)), 16, false, false),
            b'X' => fmt_integer(out, &spec, false, arg_unsigned(take(&mut next)), 16, true, false),
            b'o' => fmt_integer(out, &spec, false, arg_unsigned(take(&mut next)), 8, false, false),
            b'c' => {
                let mut tmp = [0u8; 4];
                let body: &[u8] = match take(&mut next) {
                    Arg::Char(c) => c.encode_utf8(&mut tmp).as_bytes(),
                    Arg::Bytes(b) => {
                        tmp[0] = b.first().copied().unwrap_or(0);
                        &tmp[..1]
                    }
                    arg => {
                        tmp[0] = arg_unsigned(arg) as u8;
                        &tmp[..1]
                    }
                };
                pad(out, body, &spec, false, 0);
            }
            b'f' | b'F' => {
                let v = match take(&mut next) {
                    Arg::Float(f) => f,
                    arg => arg_signed(arg) as f64,
                };
                let prec = spec.precision.unwrap_or(6);
                let mut body = format!("{:.*}", prec, v.abs()).into_bytes();
                if spec.alt && prec == 0 {
                    body.push(b'.');
                }
                let sign: &[u8] = if v.is_sign_negative() && !v.is_nan() {
                    b"-"
                } else if spec.plus {
                    b"+"
                } else if spec.space {
                    b" "
                } else {
                    b""
                };
                let full = [sign, &body[..]].concat();
                pad(out, &full, &spec, true, sign.len());
            }
            _ => {
                // Unknown conversion: emit verbatim (keeps bugs visible instead of hiding them).
                out.extend_from_slice(&fmt[conv_start..i]);
            }
        }
    }
    debug_assert!(next >= args.len(), "bprintf: unused arguments for format {:?}", bstr::BStr::new(fmt));
}

/// `bwrite!(buf, "fmt", args...)`: append C-printf-formatted bytes to `buf`
/// (a `Vec<u8>` or `&mut Vec<u8>`).  See [`bprintf`] for the supported conversions.
#[macro_export]
macro_rules! bwrite {
    ($buf:expr, $fmt:expr $(, $arg:expr)* $(,)?) => {
        $crate::string::bprintf(
            ::core::borrow::BorrowMut::<::std::vec::Vec<u8>>::borrow_mut(&mut $buf),
            ::core::convert::AsRef::<[u8]>::as_ref($fmt),
            &[$($crate::string::BArg::barg(&$arg)),*],
        )
    };
}

/// `bformat!("fmt", args...) -> BString`: C `sprintf` into a fresh byte string.
#[macro_export]
macro_rules! bformat {
    ($fmt:expr $(, $arg:expr)* $(,)?) => {{
        let mut __bformat_buf: ::std::vec::Vec<u8> = ::std::vec::Vec::new();
        $crate::string::bprintf(
            &mut __bformat_buf,
            ::core::convert::AsRef::<[u8]>::as_ref($fmt),
            &[$($crate::string::BArg::barg(&$arg)),*],
        );
        __bformat_buf
    }};
}

/// C `FORMAT_BUFFER()` post-processing: `buf` holds the complete expansion; emulate
/// `vsnprintf(buf, bufsize, ...)` into a `bufsize` byte array.
///
/// Returns the C `retval`: the length, or with `allow_truncate` the truncated length
/// (`bufsize - 1`, text ending in `...`), or `-1` when it did not fit (the buffer then holds
/// the first `bufsize - 1` bytes, exactly like the C array would).
pub fn format_buffer(buf: &mut Vec<u8>, bufsize: usize, allow_truncate: bool) -> i32 {
    if buf.len() < bufsize {
        return buf.len() as i32;
    }
    buf.truncate(bufsize.saturating_sub(1));
    if allow_truncate {
        let len = buf.len();
        for c in buf.iter_mut().skip(len.saturating_sub(3)) {
            *c = b'.';
        }
        return len as i32;
    }
    -1
}

/// C `string_nformat(buf, bufsize, bufpos, fmt, ...)` with the expansion already done
/// (`formatted`).  `buf` is truncated to `*bufpos` (0 when `None`) and the text appended,
/// limited to what a `bufsize` byte C array would hold.  `*bufpos` advances only when the text
/// fit completely.  Like C the return value is `pos < bufsize` — **truncation is not reported**.
pub fn string_nformat(buf: &mut BString, bufsize: usize, bufpos: Option<&mut usize>, formatted: &[u8]) -> bool {
    let pos = bufpos.as_ref().map_or(0, |p| **p);
    if pos >= bufsize {
        return false;
    }
    if buf.len() < pos {
        buf.resize(pos, 0);
    }
    buf.truncate(pos);
    let room = bufsize - pos;
    if formatted.len() < room {
        buf.extend_from_slice(formatted);
        if let Some(p) = bufpos {
            if !formatted.is_empty() {
                *p = pos + formatted.len();
            }
        }
    } else {
        buf.extend_from_slice(&formatted[..room - 1]);
    }
    true
}

/// `string_format!(buf, SIZE, "fmt", args...) -> bool` — C `string_format(buf, fmt, ...)` where
/// `SIZE` is the C `sizeof(buf)`.  Overwrites `buf`.
#[macro_export]
macro_rules! string_format {
    ($buf:expr, $size:expr, $fmt:expr $(, $arg:expr)* $(,)?) => {
        $crate::string::string_nformat(
            ::core::borrow::BorrowMut::<::std::vec::Vec<u8>>::borrow_mut(&mut $buf),
            $size,
            None,
            &$crate::bformat!($fmt $(, $arg)*),
        )
    };
}

/// `string_format_from!(buf, SIZE, &mut pos, "fmt", args...) -> bool` — C `string_format_from`
/// / `string_nformat(buf, sizeof(buf), &pos, fmt, ...)`: write at `pos`, advance `pos`.
#[macro_export]
macro_rules! string_format_from {
    ($buf:expr, $size:expr, $from:expr, $fmt:expr $(, $arg:expr)* $(,)?) => {
        $crate::string::string_nformat(
            ::core::borrow::BorrowMut::<::std::vec::Vec<u8>>::borrow_mut(&mut $buf),
            $size,
            Some($from),
            &$crate::bformat!($fmt $(, $arg)*),
        )
    };
}

/*
 * Small byte helpers.
 */

/// libc's `memchr`: the same vectorised scan as the `memchr` crate for long inputs, but a
/// fraction of its fixed cost (no indirect dispatch, no generic prologue) on the short
/// strings that most calls are made with.
#[inline]
pub fn memchr(haystack: &[u8], needle: u8) -> Option<usize> {
    /* An empty slice may point nowhere, which C does not allow even for a length of 0. */
    if haystack.is_empty() {
        return None;
    }
    // SAFETY: the pointer and the length describe `haystack`.
    let found = unsafe { libc::memchr(haystack.as_ptr() as *const libc::c_void, needle as libc::c_int, haystack.len()) };

    if found.is_null() {
        None
    } else {
        Some(found as usize - haystack.as_ptr() as usize)
    }
}

/// The C-string view of a byte buffer: everything before the first NUL (all of it if none).
/// Use it wherever C applied `str*()` functions to memory that may contain NULs
/// (io lines, NUL padded arrays).
#[inline]
pub fn cstr(bytes: &[u8]) -> &[u8] {
    cstr_of(bytes)
}

/// Mutable variant of [`cstr`].
#[inline]
pub fn cstr_mut(bytes: &mut [u8]) -> &mut [u8] {
    match memchr(bytes, 0) {
        Some(n) => &mut bytes[..n],
        None => bytes,
    }
}

/// NUL-terminated copy for FFI (`execvp`, `open`, `regcomp`, ...).  Interior NULs truncate,
/// exactly as a C callee would see the string.
pub fn to_cstring(bytes: &[u8]) -> std::ffi::CString {
    std::ffi::CString::new(cstr(bytes)).expect("cstr() removed interior NULs")
}

/// Bytes of a NUL-terminated C string returned by libc (`getenv`, `strerror`, ...).
/// `NULL` gives `None`.
///
/// # Safety
/// `ptr` must be NULL or point to a NUL-terminated string that outlives the returned slice.
pub unsafe fn from_cstr<'a>(ptr: *const libc::c_char) -> Option<&'a [u8]> {
    if ptr.is_null() {
        None
    } else {
        Some(std::ffi::CStr::from_ptr(ptr).to_bytes())
    }
}

/// `getenv(3)` returning bytes (`None` when unset).  The slice points into the environment
/// block like the C pointer does.
pub fn getenv(name: &str) -> Option<&'static [u8]> {
    let name = to_cstring(name.as_bytes());
    unsafe { from_cstr(libc::getenv(name.as_ptr())) }
}

/*
 * ctype.h in the "C" locale (bytes >= 0x80 are never classified).
 */

#[inline]
pub fn isspace(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}
#[inline]
pub fn isdigit(c: u8) -> bool {
    c.is_ascii_digit()
}
#[inline]
pub fn isxdigit(c: u8) -> bool {
    c.is_ascii_hexdigit()
}
#[inline]
pub fn isalnum(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}
#[inline]
pub fn isalpha(c: u8) -> bool {
    c.is_ascii_alphabetic()
}
#[inline]
pub fn isupper(c: u8) -> bool {
    c.is_ascii_uppercase()
}
#[inline]
pub fn ispunct(c: u8) -> bool {
    c.is_ascii_punctuation()
}
#[inline]
pub fn iscntrl(c: u8) -> bool {
    c < 0x20 || c == 0x7f
}
#[inline]
pub fn isprint(c: u8) -> bool {
    (0x20..0x7f).contains(&c)
}

#[inline]
pub fn ascii_toupper(c: i32) -> i32 {
    if c >= 'a' as i32 && c <= 'z' as i32 {
        c & !0x20
    } else {
        c
    }
}

#[inline]
pub fn ascii_tolower(c: i32) -> i32 {
    if c >= 'A' as i32 && c <= 'Z' as i32 {
        c | 0x20
    } else {
        c
    }
}

/// C `strcmp()` (result < 0, 0, > 0): compares as unsigned bytes; like C, each string ends at
/// its first NUL byte (or at the end of the slice).
#[inline]
pub fn strcmp(s1: &[u8], s2: &[u8]) -> i32 {
    strncmp(s1, s2, usize::MAX)
}

/// C `strncmp(s1, s2, n)`.
#[inline]
pub fn strncmp(s1: &[u8], s2: &[u8], n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let c1 = s1.get(i).copied().unwrap_or(0);
        let c2 = s2.get(i).copied().unwrap_or(0);
        if c1 != c2 {
            return c1 as i32 - c2 as i32;
        }
        if c1 == 0 {
            break;
        }
        i += 1;
    }
    0
}

/// C `strcasecmp()` (ASCII case folding).
pub fn strcasecmp(s1: &[u8], s2: &[u8]) -> i32 {
    let mut i = 0;
    loop {
        let c1 = s1.get(i).map_or(0, |c| c.to_ascii_lowercase()) as i32;
        let c2 = s2.get(i).map_or(0, |c| c.to_ascii_lowercase()) as i32;
        if c1 != c2 || c1 == 0 {
            return c1 - c2;
        }
        i += 1;
    }
}

/// C `strncasecmp(s1, s2, n)`.
pub fn strncasecmp(s1: &[u8], s2: &[u8], n: usize) -> i32 {
    strcasecmp(&s1[..s1.len().min(n)], &s2[..s2.len().min(n)])
}

/// C `strstr(haystack, needle)` on C strings: offset of the first occurrence.
pub fn strstr(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    bstr::ByteSlice::find(cstr(haystack), cstr(needle))
}

/// C `strchr(s, c)` on a C string: offset of the first `c` (not found past a NUL).
pub fn strchr(s: &[u8], c: u8) -> Option<usize> {
    memchr(cstr(s), c)
}

/// C `strrchr(s, c)` on a C string: offset of the last `c`.
pub fn strrchr(s: &[u8], c: u8) -> Option<usize> {
    bstr::ByteSlice::rfind_byte(cstr(s), c)
}

/// C `prefixcmp(str, prefix)`: 0 when `s` starts with `prefix` (use `== 0` / `!= 0` like C,
/// or simply `s.starts_with(prefix)`).
#[inline]
pub fn prefixcmp(s: &[u8], prefix: &[u8]) -> i32 {
    strncmp(s, prefix, prefix.len())
}

/// C `atoi()`: optional blanks, optional sign, decimal digits; 0 when nothing parses.
/// Like glibc (`(int) strtol(s, NULL, 10)`): the value saturates at `LONG_MIN`/`LONG_MAX`
/// before being truncated to `int`.
#[inline]
pub fn atoi(s: &[u8]) -> i32 {
    atol(s) as i32
}

/// C `atol()` (`strtol(s, NULL, 10)`): like [`atoi`] without the truncation to `int`.
pub fn atol(s: &[u8]) -> i64 {
    let mut i = 0;
    while i < s.len() && isspace(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'-' || s[i] == b'+') {
        neg = s[i] == b'-';
        i += 1;
    }
    let mut v: i64 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        let digit = (s[i] - b'0') as i64;
        v = if neg {
            v.checked_mul(10).and_then(|v| v.checked_sub(digit)).unwrap_or(i64::MIN)
        } else {
            v.checked_mul(10).and_then(|v| v.checked_add(digit)).unwrap_or(i64::MAX)
        };
        i += 1;
    }
    v
}

/// C `strtoul(s, &end, 10)`: returns `(value, bytes consumed)`; `(0, 0)` when no digits.
pub fn strtoul(s: &[u8]) -> (u64, usize) {
    let mut i = 0;
    while i < s.len() && isspace(s[i]) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'-' || s[i] == b'+') {
        neg = s[i] == b'-';
        i += 1;
    }
    let start = i;
    let mut v: u64 = 0;
    let mut overflow = false;
    while i < s.len() && s[i].is_ascii_digit() {
        let (m, o1) = v.overflowing_mul(10);
        let (a, o2) = m.overflowing_add((s[i] - b'0') as u64);
        overflow |= o1 || o2;
        v = a;
        i += 1;
    }
    if i == start {
        return (0, 0);
    }
    if overflow {
        return (u64::MAX, i);
    }
    (if neg { v.wrapping_neg() } else { v }, i)
}

/*
 * Rev: char id[SIZEOF_REV]
 */

/// Number of id bytes a [`Rev`] holds inline: a full SHA-1.
const REV_INLINE: usize = 40;

/// A commit id buffer: the Rust counterpart of `char id[SIZEOF_REV]` (at most
/// `SIZEOF_REV - 1` = 64 bytes, `Copy`, all-zero = empty).  Derefs to `&[u8]`.
///
/// It is 41 bytes: ids of up to 40 bytes (a full SHA-1) are stored inline.  Longer ones
/// (SHA-256) are interned in a process-wide table ([`intern_long_rev`]) and the buffer
/// holds the address of the interned bytes, so rows and refs of SHA-1 repositories keep
/// their size.
#[derive(Clone, Copy)]
pub struct Rev {
    len: u8,
    buf: [u8; REV_INLINE],
}

impl Rev {
    pub const EMPTY: Rev = Rev { len: 0, buf: [0; REV_INLINE] };

    #[inline]
    pub const fn new() -> Rev {
        Rev::EMPTY
    }

    /// Copy at most `SIZEOF_REV - 1` bytes of `src` (no other processing; see
    /// [`string_copy_rev`] for the C helper that stops at blanks).
    #[inline]
    pub fn from_bytes(src: &[u8]) -> Rev {
        let mut rev = Rev::EMPTY;
        rev.set(src);
        rev
    }

    #[inline]
    pub fn set(&mut self, src: &[u8]) {
        if src.len() <= REV_INLINE {
            self.buf[..src.len()].copy_from_slice(src);
            self.len = src.len() as u8;
        } else {
            self.set_long(src);
        }
    }

    #[cold]
    #[inline(never)]
    fn set_long(&mut self, src: &[u8]) {
        let len = src.len().min(SIZEOF_REV - 1);
        let text = intern_long_rev(&src[..len]);

        self.buf[..std::mem::size_of::<usize>()].copy_from_slice(&(text as usize).to_ne_bytes());
        self.len = len as u8;
    }

    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        if self.len as usize <= REV_INLINE {
            &self.buf[..self.len as usize]
        } else {
            self.long_bytes()
        }
    }

    /// Is the id stored out of line (longer than a SHA-1)?
    #[inline]
    pub fn is_long(&self) -> bool {
        self.len as usize > REV_INLINE
    }

    /// The interned bytes of a long id: they are never freed or moved.
    #[inline]
    pub fn long_bytes(&self) -> &'static [u8] {
        debug_assert!(self.is_long());
        let mut addr = [0u8; std::mem::size_of::<usize>()];

        addr.copy_from_slice(&self.buf[..std::mem::size_of::<usize>()]);
        // SAFETY: the address was returned by intern_long_rev() for `len` bytes.
        unsafe { std::slice::from_raw_parts(usize::from_ne_bytes(addr) as *const u8, self.len as usize) }
    }

    /// The id for the interned bytes `text` (from [`Rev::long_bytes`]).
    #[inline]
    pub fn from_long_bytes(text: &'static [u8]) -> Rev {
        debug_assert!(text.len() > REV_INLINE && text.len() < SIZEOF_REV);
        let mut rev = Rev::EMPTY;

        rev.buf[..std::mem::size_of::<usize>()].copy_from_slice(&(text.as_ptr() as usize).to_ne_bytes());
        rev.len = text.len() as u8;
        rev
    }
}

/// The table behind long [`Rev`]s: every distinct id of 41 to 64 bytes is stored once, in
/// leaked chunks, for the lifetime of the process.
struct LongRevs {
    /// Open addressing hash table of `(address, length)` (length 0 = free slot); the size
    /// is a power of two.
    table: Vec<(usize, usize)>,
    count: usize,
    /// Free space of the current chunk.
    chunk: &'static mut [u8],
}

static LONG_REVS: std::sync::Mutex<LongRevs> = std::sync::Mutex::new(LongRevs { table: Vec::new(), count: 0, chunk: &mut [] });

/// Intern `id` (`REV_INLINE < id.len() < SIZEOF_REV`) and return the address of its copy.
#[cold]
#[inline(never)]
fn intern_long_rev(id: &[u8]) -> *const u8 {
    #[inline]
    fn hash(id: &[u8]) -> usize {
        const K: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut hash: u64 = id.len() as u64;

        for chunk in id.chunks(8) {
            let mut word = [0u8; 8];

            word[..chunk.len()].copy_from_slice(chunk);
            hash = (hash.rotate_left(5) ^ u64::from_le_bytes(word)).wrapping_mul(K);
        }
        (hash ^ (hash >> 32)) as usize
    }

    #[inline]
    fn entry_bytes(entry: (usize, usize)) -> &'static [u8] {
        // SAFETY: entries are slices of leaked chunks.
        unsafe { std::slice::from_raw_parts(entry.0 as *const u8, entry.1) }
    }

    let mut revs = LONG_REVS.lock().unwrap_or_else(|err| err.into_inner());
    let revs = &mut *revs;

    if (revs.count + 1) * 2 > revs.table.len() {
        let size = (revs.table.len() * 2).max(64);
        let old = std::mem::replace(&mut revs.table, vec![(0, 0); size]);

        for entry in old {
            if entry.1 != 0 {
                let mut slot = hash(entry_bytes(entry)) & (size - 1);

                while revs.table[slot].1 != 0 {
                    slot = (slot + 1) & (size - 1);
                }
                revs.table[slot] = entry;
            }
        }
    }

    let mask = revs.table.len() - 1;
    let mut slot = hash(id) & mask;

    loop {
        let entry = revs.table[slot];

        if entry.1 == 0 {
            break;
        }
        if entry_bytes(entry) == id {
            return entry.0 as *const u8;
        }
        slot = (slot + 1) & mask;
    }

    if revs.chunk.len() < id.len() {
        /* Grow with the number of ids: 1 kB for the handful of a small repository. */
        let size = (revs.count * 32).clamp(1024, 1 << 20);

        revs.chunk = Box::leak(vec![0u8; size].into_boxed_slice());
    }

    let (text, rest) = std::mem::take(&mut revs.chunk).split_at_mut(id.len());

    revs.chunk = rest;
    text.copy_from_slice(id);
    revs.table[slot] = (text.as_ptr() as usize, id.len());
    revs.count += 1;
    text.as_ptr()
}

const _: () = assert!(std::mem::size_of::<Rev>() == 41 && std::mem::size_of::<usize>() <= REV_INLINE);

impl Default for Rev {
    #[inline]
    fn default() -> Rev {
        Rev::EMPTY
    }
}
impl std::ops::Deref for Rev {
    type Target = [u8];
    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_bytes()
    }
}
impl AsRef<[u8]> for Rev {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}
impl PartialEq for Rev {
    #[inline]
    fn eq(&self, other: &Rev) -> bool {
        if self.is_long() {
            /* Interned: equal ids have equal addresses. */
            return self.len == other.len && self.buf[..std::mem::size_of::<usize>()] == other.buf[..std::mem::size_of::<usize>()];
        }
        self.as_bytes() == other.as_bytes()
    }
}
impl Eq for Rev {}
impl PartialEq<[u8]> for Rev {
    #[inline]
    fn eq(&self, other: &[u8]) -> bool {
        self.as_bytes() == other
    }
}
impl std::hash::Hash for Rev {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_bytes().hash(state)
    }
}
impl std::fmt::Debug for Rev {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", bstr::BStr::new(self.as_bytes()))
    }
}

/// Destination of the C "copy into a fixed char array" helpers: `Vec<u8>` and [`Rev`].
pub trait StrBuf {
    /// Replace the contents with `src` (a `Rev` keeps at most `SIZEOF_REV - 1` bytes).
    fn assign(&mut self, src: &[u8]);
}
impl StrBuf for Vec<u8> {
    #[inline]
    fn assign(&mut self, src: &[u8]) {
        self.clear();
        self.extend_from_slice(src);
    }
}
impl StrBuf for Rev {
    #[inline]
    fn assign(&mut self, src: &[u8]) {
        self.set(src);
    }
}

/*
 * Strings.
 */

pub fn string_isnumber(str: &[u8]) -> bool {
    let str = cstr(str);
    !str.is_empty() && str.iter().all(|&c| isdigit(c))
}

pub fn iscommit(str: &[u8]) -> bool {
    let str = cstr(str);
    str.iter().all(|&c| isxdigit(c)) && 7 <= str.len() && str.len() < repo_sizeof_rev()
}

/// `get_graph_indent(str)`: `strspn(str, "*|\\/_ ")`.
pub fn get_graph_indent(str: &[u8]) -> usize {
    str.iter().take_while(|&&c| matches!(c, b'*' | b'|' | b'\\' | b'/' | b'_' | b' ')).count()
}

/// C `suffixcmp(str, slen, suffix)`; `slen < 0` means "use strlen(str)".  0 on match.
pub fn suffixcmp(str: &[u8], slen: i32, suffix: &[u8]) -> i32 {
    let len = if slen >= 0 { (slen as usize).min(str.len()) } else { str.len() };
    if suffix.len() < len {
        // C: strcmp(str + len - suffixlen, suffix) compares up to the terminating NUL of
        // `str`, which may lie beyond `len` when a shorter `slen` was passed.
        strcmp(&str[len - suffix.len()..], suffix)
    } else {
        -1
    }
}

/// C `string_ncopy_do(dst, dstlen, src, srclen)` with `srclen == src.len()`:
/// `dst` becomes at most `dstlen - 1` bytes of `src`, stopping at a NUL in `src`.
pub fn string_ncopy_do<D: StrBuf + ?Sized>(dst: &mut D, dstlen: usize, src: &[u8]) {
    let src = cstr(src);
    let srclen = src.len().min(dstlen.saturating_sub(1));
    dst.assign(&src[..srclen]);
}

/// C `string_ncopy(dst, src, srclen)` / `string_copy(dst, src)`: `dstlen` is the C
/// `sizeof(dst)` (`SIZEOF_STR`, `SIZEOF_REF`, ...), `src` already cut to `srclen`.
#[inline]
pub fn string_ncopy<D: StrBuf + ?Sized>(dst: &mut D, dstlen: usize, src: &[u8]) {
    string_ncopy_do(dst, dstlen, src)
}

/// C `string_copy_rev(dst, src)`: copy the id at the start of `src` (up to the first blank or
/// NUL, at most the id length of the repository: 40 bytes, 64 with SHA-256).  An empty `src`
/// leaves `dst` untouched.
pub fn string_copy_rev<D: StrBuf + ?Sized>(dst: &mut D, src: &[u8]) {
    if src.is_empty() || src[0] == 0 {
        return;
    }
    let sizeof_rev = repo_sizeof_rev();
    let mut srclen = 0;
    while srclen < sizeof_rev {
        if srclen >= src.len() || src[srclen] == 0 || isspace(src[srclen]) {
            break;
        }
        srclen += 1;
    }
    string_ncopy_do(dst, sizeof_rev, &src[..srclen]);
}

/// C `string_copy_rev_from_commit_line(dst, src)`: `src` is a "commit <id>" line.
pub fn string_copy_rev_from_commit_line<D: StrBuf + ?Sized>(dst: &mut D, src: &[u8]) {
    let mut src = src.get(get_graph_indent(src) + "commit ".len()..).unwrap_or(b"");
    while let [c, rest @ ..] = src {
        if *c == 0 || isalnum(*c) {
            break;
        }
        src = rest;
    }
    string_copy_rev(dst, src);
}

/// `string_rev_is_null(rev)`: does `rev` start with the all-zero id?
#[inline]
pub fn string_rev_is_null(rev: &[u8]) -> bool {
    rev.starts_with(null_id())
}

/// C `string_concat_path(dst, path1, path2)` (`dstlen` = C `sizeof(dst)`).
pub fn string_concat_path(dst: &mut BString, dstlen: usize, path1: &[u8], path2: &[u8]) -> bool {
    let formatted = if path1.is_empty() || path1.ends_with(b"/") {
        bformat!("%s%s", path1, path2)
    } else {
        bformat!("%s/%s", path1, path2)
    };
    string_nformat(dst, dstlen, None, &formatted)
}

/// C `string_expand(dst, dstlen, src, srclen, tabsize)`: expand tabs, blank out control
/// characters.  `dst` is overwritten and holds at most `dstlen - 1` bytes; stops at a NUL in
/// `src`.  Returns the number of source bytes consumed.
pub fn string_expand(dst: &mut BString, dstlen: usize, src: &[u8], tabsize: i32) -> usize {
    let limit = dstlen - 1;
    let tabsize = tabsize as usize;
    let mut pos = 0;

    dst.clear();
    while dst.len() < limit && pos < src.len() && src[pos] != 0 {
        let c = src[pos];
        let size = dst.len();

        if c == b'\t' {
            let mut expanded = tabsize - (size % tabsize);

            if expanded + size >= limit {
                expanded = limit - size;
            }
            dst.resize(size + expanded, b' ');
        } else if isspace(c) || iscntrl(c) {
            dst.push(b' ');
        } else {
            dst.push(c);
        }
        pos += 1;
    }

    pos
}

/// Like [`string_expand`] for a piece of a line that starts at the display column `column` of
/// the line, which is advanced past the piece.  Tab stops are counted in display columns
/// from the start of the line, as in [`utf8_length`]; C counts the bytes of the piece.
pub fn string_expand_at(dst: &mut BString, dstlen: usize, src: &[u8], tabsize: i32, column: &mut usize) -> usize {
    let limit = dstlen - 1;
    let tabsize = tabsize as usize;
    let mut pos = 0;

    dst.clear();
    while pos < src.len() && src[pos] != 0 {
        let c = src[pos];
        let (mut bytes, mut width) = (1, 1);

        if c == b'\t' {
            width = (tabsize - *column % tabsize).min(limit);
        } else if c >= 0x80 {
            let (length, unicode) = utf8proc_iterate(&src[pos..]);

            if unicode >= 0 {
                bytes = length as usize;
                width = utf8data::charwidth(unicode as u32) as usize;
            }
        }

        if dst.len() + bytes.max(width) > limit {
            break;
        }
        if bytes == 1 && (isspace(c) || iscntrl(c)) {
            dst.resize(dst.len() + width, b' ');
        } else {
            dst.extend_from_slice(&src[pos..pos + bytes]);
        }
        *column += width;
        pos += bytes;
    }

    pos
}

/// C `string_trim_end(name)`: strip trailing blanks.  NB: like C, never shortens below one
/// byte (`while (namelen > 0 && ...)`), so `" "` stays `" "`.
pub fn string_trim_end(name: &[u8]) -> &[u8] {
    let mut name = cstr(name);
    while name.len() > 1 && isspace(name[name.len() - 1]) {
        name = &name[..name.len() - 1];
    }
    name
}

/// C `string_trim(name)`: skip leading blanks, then [`string_trim_end`].
pub fn string_trim(name: &[u8]) -> &[u8] {
    let mut name = cstr(name);
    while let [c, rest @ ..] = name {
        if !isspace(*c) {
            break;
        }
        name = rest;
    }
    string_trim_end(name)
}

/// In-place [`string_trim_end`] for owned buffers.
pub fn string_trim_end_vec(name: &mut BString) {
    let len = string_trim_end(name).len();
    name.truncate(len);
}

/// C `strcmp_null(s1, s2)`.
pub fn strcmp_null(s1: Option<&[u8]>, s2: Option<&[u8]>) -> i32 {
    match (s1, s2) {
        (Some(a), Some(b)) => strcmp(a, b),
        (a, b) => a.is_some() as i32 - b.is_some() as i32,
    }
}

/// C `strcmp_numeric(s1, s2)` (version-aware ref name ordering).
pub fn strcmp_numeric(s1: &[u8], s2: &[u8]) -> i32 {
    let at = |s: &[u8], i: usize| s.get(i).copied().unwrap_or(0);
    let mut number: i32 = 0;
    let mut i = 0;

    while at(s1, i) != 0 && at(s2, i) != 0 && at(s1, i) == at(s2, i) {
        let c = at(s1, i);

        if isdigit(c) {
            number = number.wrapping_mul(10).wrapping_add((c - b'0') as i32);
        } else {
            number = 0;
        }
        i += 1;
    }

    let rest1 = &s1[i.min(s1.len())..];
    let rest2 = &s2[i.min(s2.len())..];
    let num1 = number.wrapping_mul(10).wrapping_add(atoi(rest1));
    let num2 = number.wrapping_mul(10).wrapping_add(atoi(rest2));

    if num1 != num2 {
        return num2.wrapping_sub(num1);
    }

    let c1 = at(s1, i);
    let c2 = at(s2, i);
    if (c1 != 0) != (c2 != 0) {
        return (c2 != 0) as i32 - (c1 != 0) as i32;
    }
    c1 as i8 as i32 - c2 as i8 as i32
}

/*
 * Unicode / UTF-8 handling (utf8proc 2.12 compatible; tables in utf8data.rs).
 */

pub fn unicode_width(c: u64, tab_size: i32) -> i32 {
    if c == 0 {
        /*
         * xterm mk_wcwidth() returns 0 for NUL, which causes two tig
         * tests to fail, which seems like a tig bug.  Return 1 here
         * as a workaround.
         */
        return 1;
    }
    if c == b'\t' as u64 {
        return tab_size;
    }

    /* C: utf8proc_charwidth((utf8proc_int32_t) c); negative and too large values give the
     * width of utf8proc's "unassigned" property (1). */
    utf8data::charwidth(c as u32)
}

/// `utf8proc_utf8class[]` with the illegal bytes (0) already mapped to 1.
#[inline]
fn utf8_class(byte: u8) -> u8 {
    if byte < 0xc0 {
        1
    } else if byte < 0xe0 {
        2
    } else if byte < 0xf0 {
        3
    } else if byte < 0xf8 {
        4
    } else {
        1
    }
}

/// Number of bytes of the UTF-8 character starting with the first byte of `string`
/// (1 for illegal lead bytes; an empty slice is C's terminating NUL: 1).
#[inline]
pub fn utf8_char_length(string: &[u8]) -> u8 {
    match string.first() {
        Some(&byte) => utf8_class(byte),
        None => 1,
    }
}

/// `UTF8PROC_ERROR_INVALIDUTF8`.
const UTF8PROC_ERROR_INVALIDUTF8: isize = -3;

#[inline(always)]
fn utf_cont(ch: u8) -> bool {
    (ch & 0xc0) == 0x80
}

/// Port of `utf8proc_iterate(str, strlen, &dst)` with `strlen == str.len()`: returns
/// `(bytes read, code point)`.  On invalid input the code point is -1 and the first value
/// is the (negative) utf8proc error code; an empty slice gives `(0, -1)`.
#[inline]
pub fn utf8proc_iterate(str: &[u8]) -> (isize, i32) {
    let len = str.len();
    if len == 0 {
        return (0, -1);
    }
    let uc = str[0] as i32;
    if uc < 0x80 {
        return (1, uc);
    }
    // Must be between 0xc2 and 0xf4 inclusive to be valid
    if (uc - 0xc2) as u32 > (0xf4 - 0xc2) {
        return (UTF8PROC_ERROR_INVALIDUTF8, -1);
    }
    if uc < 0xe0 {
        // 2-byte sequence
        // Must have valid continuation character
        if len < 2 || !utf_cont(str[1]) {
            return (UTF8PROC_ERROR_INVALIDUTF8, -1);
        }
        return (2, ((uc & 0x1f) << 6) | (str[1] & 0x3f) as i32);
    }
    if uc < 0xf0 {
        // 3-byte sequence
        if len < 3 || !utf_cont(str[1]) || !utf_cont(str[2]) {
            return (UTF8PROC_ERROR_INVALIDUTF8, -1);
        }
        // Check for surrogate chars
        if uc == 0xed && str[1] > 0x9f {
            return (UTF8PROC_ERROR_INVALIDUTF8, -1);
        }
        let uc = ((uc & 0xf) << 12) | (((str[1] & 0x3f) as i32) << 6) | (str[2] & 0x3f) as i32;
        if uc < 0x800 {
            return (UTF8PROC_ERROR_INVALIDUTF8, -1);
        }
        return (3, uc);
    }
    // 4-byte sequence
    // Must have 3 valid continuation characters
    if len < 4 || !utf_cont(str[1]) || !utf_cont(str[2]) || !utf_cont(str[3]) {
        return (UTF8PROC_ERROR_INVALIDUTF8, -1);
    }
    // Make sure in correct range (0x10000 - 0x10ffff)
    if uc == 0xf0 {
        if str[1] < 0x90 {
            return (UTF8PROC_ERROR_INVALIDUTF8, -1);
        }
    } else if uc == 0xf4 {
        if str[1] > 0x8f {
            return (UTF8PROC_ERROR_INVALIDUTF8, -1);
        }
    }
    (4, ((uc & 7) << 18) | (((str[1] & 0x3f) as i32) << 12) | (((str[2] & 0x3f) as i32) << 6) | (str[3] & 0x3f) as i32)
}

/// Decode the UTF-8 character at the start of `string` (`length` = `string.len()`);
/// 0 for invalid sequences.
pub fn utf8_to_unicode(string: &[u8]) -> u64 {
    let (_, unicode) = utf8proc_iterate(string);

    /* Invalid characters could return the special 0xfffd value but NUL
     * should be just as good. */
    if unicode < 0 {
        0
    } else {
        unicode as u64
    }
}

/// Is `c` an ASCII character of width 1 (`utf8proc_charwidth()` is 0 for the C0 controls
/// and DEL)?
#[inline(always)]
fn ascii_printable(c: u8) -> bool {
    c.wrapping_sub(0x20) < 0x5f
}

/// C `utf8_length(&start, max_bytes, skip, &width, max_width, &trimmed, reserve, tab_size)`.
///
/// Calculates how much of string can be shown within the given maximum width
/// and sets trimmed parameter to non-zero value if all of string could not be
/// shown. If the reserve flag is true, it will reserve at least one
/// trailing character, which can be useful when drawing a delimiter.
///
/// `string` is the text to measure: **all of it is processed, like C does with an explicit
/// `max_bytes`** (a NUL byte is a zero-width character then).  Where C passed `max_bytes < 0`
/// ("up to the terminating NUL") pass `cstr(text)` if the text may contain NUL bytes.
/// `*start` is the byte offset into `string` of the C `*start` pointer: where scanning
/// begins on entry (normally 0), advanced past skipped columns on return.  Returns the number
/// of bytes to output starting at `*start`.
///
/// NB: with `skip > 0` and `reserve` C can step back in front of the advanced `*start` and
/// return a "negative" `size_t`; the only such caller (`draw_chars`) stores it in an `int` and
/// tests `len > 0`.  This port returns 0 in that case, which behaves identically there.
#[allow(clippy::too_many_arguments)]
pub fn utf8_length(
    string: &[u8],
    start: &mut usize,
    mut skip: usize,
    width: &mut i32,
    max_width: usize,
    trimmed: &mut i32,
    reserve: bool,
    tab_size: i32,
) -> usize {
    let end = string.len();
    let mut pos = *start;
    let mut begin = *start;
    let mut last_bytes: usize = 0;
    let mut last_ucwidth: i32 = 0;
    let mut w: i32 = 0;

    *trimmed = 0;

    while pos < end {
        let byte = string[pos];
        let bytes: usize;
        let ucwidth: i32;

        if byte < 0x80 {
            if skip == 0 && ascii_printable(byte) {
                /* Fast path: a run of printable ASCII (one column, one byte each) that is
                 * known to fit can be taken in one go; the generic code below handles the
                 * character that exceeds max_width. */
                let mut limit = end - pos;
                if max_width > 0 {
                    limit = limit.min(max_width.saturating_sub(w as usize));
                }
                let run = string[pos..pos + limit].iter().take_while(|&&c| ascii_printable(c)).count();
                if run > 0 {
                    pos += run;
                    w += run as i32;
                    last_bytes = 1;
                    last_ucwidth = 1;
                    continue;
                }
            }
            bytes = 1;
            ucwidth = if byte == b'\t' { tab_size - (w % tab_size) } else { ascii_printable(byte) as i32 };
        } else {
            /* Change representation to figure out whether it is a
             * single- or double-width character and assume a width
             * and size of 1 for invalid UTF-8 encoding (can be
             * ISO-8859-1, Windows-1252, ...). */
            let (nbytes, unicode) = utf8proc_iterate(&string[pos..]);

            if unicode < 0 {
                ucwidth = 1;
                bytes = 1;
            } else {
                bytes = nbytes as usize;
                ucwidth = utf8data::charwidth(unicode as u32);
            }
        }

        if skip > 0 {
            skip -= if ucwidth as usize <= skip { ucwidth as usize } else { skip };
            begin += bytes;
        }
        w += ucwidth;
        if max_width > 0 && w as usize > max_width {
            *trimmed = 1;
            w -= ucwidth;
            if reserve && w as usize == max_width {
                pos = pos.wrapping_sub(last_bytes);
                w -= last_ucwidth;
            }
            break;
        }

        pos += bytes;
        if ucwidth != 0 {
            last_bytes = bytes;
            last_ucwidth = ucwidth;
        } else {
            last_bytes += bytes;
        }
    }

    *width = w;
    *start = begin;
    (pos as isize).wrapping_sub(begin as isize).max(0) as usize
}

/// C `utf8_width_of(text, max_bytes, max_width)`; pass `&text[..max_bytes]` for a byte limit
/// (`cstr(text)` for C's `max_bytes == -1` if the text may contain NUL bytes) and `-1` for
/// "no width limit".
pub fn utf8_width_of(text: &[u8], max_width: i32) -> i32 {
    let mut text_width = 0;
    let mut tmp = 0;
    let mut trimmed = 0;

    utf8_length(text, &mut tmp, 0, &mut text_width, max_width as usize, &mut trimmed, false, 1);
    text_width
}

/// `utf8_width_max(text, width)`.
#[inline]
pub fn utf8_width_max(text: &[u8], max_width: i32) -> i32 {
    utf8_width_of(text, max_width)
}

/// `utf8_width(text)`.
#[inline]
pub fn utf8_width(text: &[u8]) -> i32 {
    utf8_width_max(text, -1)
}

/// C `utf8_string_contains(text, category)` for the only category tig asks for
/// (`UTF8PROC_CATEGORY_LU`).  Stops at a NUL byte (`strlen(text)`) and at the first invalid
/// sequence.
fn utf8_string_contains(text: &[u8]) -> bool {
    let mut text = cstr(text);

    while !text.is_empty() {
        let byte = text[0];

        if byte < 0x80 {
            if byte.is_ascii_uppercase() {
                return true;
            }
            text = &text[1..];
            continue;
        }

        let (slen, unicode) = utf8proc_iterate(text);

        if slen <= 0 {
            break;
        }

        if utf8data::is_uppercase(unicode as u32) {
            return true;
        }

        text = &text[slen as usize..];
    }

    false
}

pub fn utf8_string_contains_uppercase(search: &[u8]) -> bool {
    utf8_string_contains(search)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printf_basics() {
        assert_eq!(bformat!("%s-%d-%u-%c", "ab", -5, 7u32, b'x'), b"ab--5-7-x");
        assert_eq!(bformat!("[%-5s][%5s][%.2s][%.*s]", "ab", b"cd".as_ref(), "xyz", 1, "qq"), b"[ab   ][   cd][xy][q]");
        assert_eq!(bformat!("%06o %5o %x %3zu %-*s|", 0o100644, 0o755, 255, 7usize, 4, "a"), b"100644   755 ff   7 a   |");
        assert_eq!(bformat!("%.0f%% %.1f %.2f", 50.0, 1.25, 0.5), b"50% 1.2 0.50");
        assert_eq!(bformat!("%lu %lld %3u", 5u64, -7i64, 9), b"5 -7   9");
        assert_eq!(bformat!("%s", b"ab\0cd".as_ref()), b"ab");
        assert_eq!(bformat!("%u", -1i32), b"4294967295");
        assert_eq!(bformat!("%s%c", "a", 0), b"a\0");
        assert_eq!(bformat!("%05d|%+d|% d|%.3d", -42, 5, 5, 7), b"-0042|+5| 5|007");
    }

    /// Differential test of the printf engine against libc's `snprintf`.
    #[test]
    #[cfg_attr(miri, ignore = "compares with a function of libc")]
    fn printf_matches_libc() {
        fn c_fmt(fmt: &str, call: impl Fn(*mut libc::c_char, usize, *const libc::c_char) -> i32) -> Vec<u8> {
            let cfmt = std::ffi::CString::new(fmt).unwrap();
            let mut buf = vec![0u8; 512];
            let len = call(buf.as_mut_ptr() as *mut libc::c_char, buf.len(), cfmt.as_ptr());
            buf.truncate(len as usize);
            buf
        }
        let ints: [i64; 11] = [0, 1, -1, 7, -42, 255, 4096, 100644, -100644, i32::MAX as i64, i32::MIN as i64];
        for flags in ["", "-", "0", "+", " ", "#", "-0", "+0", " 0", "-+", "#0", "-#"] {
            for width in ["", "1", "5", "12"] {
                for prec in ["", ".0", ".3", ".10"] {
                    for conv in ["d", "i", "u", "x", "X", "o"] {
                        let fmt = format!("[%{flags}{width}{prec}{conv}]");
                        for &v in &ints {
                            let expected = c_fmt(&fmt, |buf, n, f| unsafe { libc::snprintf(buf, n, f, v as libc::c_int) });
                            assert_eq!(bformat!(&fmt, v as i32), expected, "{fmt} with {v}");
                        }
                        let lfmt = format!("[%{flags}{width}{prec}l{conv}]");
                        for v in [0i64, -1, 1 << 40, -(1 << 40), i64::MAX, i64::MIN] {
                            let expected = c_fmt(&lfmt, |buf, n, f| unsafe { libc::snprintf(buf, n, f, v as libc::c_long) });
                            assert_eq!(bformat!(&lfmt, v), expected, "{lfmt} with {v}");
                        }
                    }
                    for flags in ["", "-"] {
                        let fmt = format!("[%{flags}{width}{prec}s]");
                        for text in ["", "a", "hello", "a much longer string"] {
                            let ctext = std::ffi::CString::new(text).unwrap();
                            let expected = c_fmt(&fmt, |buf, n, f| unsafe { libc::snprintf(buf, n, f, ctext.as_ptr()) });
                            assert_eq!(bformat!(&fmt, text), expected, "{fmt} with {text:?}");
                        }
                    }
                    for flags in ["", "-", "0", "+", " ", "#"] {
                        let fmt = format!("[%{flags}{width}{prec}f]");
                        for v in [0.0f64, 0.5, 1.5, 2.5, -0.25, 99.999, 1234567.891, 0.045, 100.0] {
                            let expected = c_fmt(&fmt, |buf, n, f| unsafe { libc::snprintf(buf, n, f, v) });
                            assert_eq!(bformat!(&fmt, v), expected, "{fmt} with {v}");
                        }
                    }
                }
            }
        }
        for (width, prec) in [(0, 0), (5, 2), (-5, 2), (3, -1), (10, 4)] {
            let expected = c_fmt("[%*.*s|%*d|%-*u]", |buf, n, f| unsafe {
                libc::snprintf(buf, n, f, width as libc::c_int, prec as libc::c_int, c"abcdef".as_ptr(), width as libc::c_int, 42 as libc::c_int, width as libc::c_int, 7 as libc::c_uint)
            });
            assert_eq!(bformat!("[%*.*s|%*d|%-*u]", width, prec, "abcdef", width, 42, width, 7u32), expected);
        }
        let expected = c_fmt("%c%5c%-3c|%%|%3d%%", |buf, n, f| unsafe { libc::snprintf(buf, n, f, 'a' as libc::c_int, 'b' as libc::c_int, 'c' as libc::c_int, 50 as libc::c_int) });
        assert_eq!(bformat!("%c%5c%-3c|%%|%3d%%", b'a', 'b', b'c' as i32, 50), expected);
    }

    #[test]
    fn c_string_helpers() {
        assert_eq!(cstr(b"ab\0cd"), b"ab");
        assert_eq!(cstr(b"abcd"), b"abcd");
        assert_eq!(strcmp(b"abc", b"abd").signum(), -1);
        assert_eq!(strcmp(b"abc", b"ab").signum(), 1);
        assert_eq!(strcmp(b"abc\0x", b"abc"), 0);
        assert_eq!(strncmp(b"abcdef", b"abcxyz", 3), 0);
        assert_ne!(strncmp(b"abcdef", b"abcxyz", 4), 0);
        assert_eq!(strncmp(b"ab", b"ab", 10), 0);
        assert_eq!(strcasecmp(b"HeLLo", b"hello"), 0);
        assert_eq!(strncasecmp(b"MAIN", b"mainline", 4), 0);
        assert_eq!(prefixcmp(b"commit abc", b"commit "), 0);
        assert_ne!(prefixcmp(b"comm", b"commit "), 0);
        assert_eq!(atoi(b"  42abc"), 42);
        assert_eq!(atoi(b"-17"), -17);
        assert_eq!(atoi(b"+5"), 5);
        assert_eq!(atoi(b"x"), 0);
        assert_eq!(strtoul(b"123 rest"), (123, 3));
        assert_eq!(suffixcmp(b"diff-highlight.perl", 19, b".perl"), 0);
        assert!(string_isnumber(b"12345"));
        assert!(!string_isnumber(b"12a45"));
        assert!(!string_isnumber(b""));
        assert!(iscommit(b"0123456789abcdef0123456789abcdef01234567"));
        assert!(iscommit(b"0123456789abcdef"));
        assert!(!iscommit(b"012345"));
        assert!(!iscommit(b"0123456789abcdefg"));
        assert_eq!(string_trim_end(b"abc  \n"), b"abc");
        assert_eq!(strcmp_null(None, None), 0);
        assert_eq!(strcmp_null(None, Some(b"a")), -1);
        assert_eq!(strcmp_null(Some(b"a"), None), 1);
        let mut dst = BString::new();
        string_ncopy_do(&mut dst, 4, b"abcdefg");
        assert_eq!(dst, b"abc");
        string_ncopy(&mut dst, 16, b"xy\0zz");
        assert_eq!(dst, b"xy");
        let mut path = BString::new();
        assert!(string_concat_path(&mut path, 64, b"dir", b"file"));
        assert_eq!(path, b"dir/file");
        assert!(string_concat_path(&mut path, 64, b"", b"file"));
        assert_eq!(path, b"file");
    }

    #[test]
    #[cfg_attr(miri, ignore = "compares with a function of libc")]
    fn expand_and_numeric_compare() {
        extern "C" {
            fn atoi(s: *const libc::c_char) -> libc::c_int;
        }
        /* What does not fit is undefined in C; musl and macOS have other results than glibc. */
        let overflowing: &[&str] = if cfg!(target_env = "gnu") { &["2147483648", "-2147483649", "99999999999999999999", "-99999999999999999999"] } else { &[] };
        for text in ["0", "42", "-17", "  +8x", "", "abc"].iter().chain(overflowing).copied() {
            let ctext = std::ffi::CString::new(text).unwrap();
            assert_eq!(super::atoi(text.as_bytes()), unsafe { atoi(ctext.as_ptr()) }, "atoi({text:?})");
        }

        let mut dst = BString::new();
        assert_eq!(string_expand(&mut dst, 64, b"a\tbc\tx\x01y\r", 8), 9);
        assert_eq!(dst, b"a       bc      x y ");
        assert_eq!(string_expand(&mut dst, 6, b"a\tbc", 8), 2);
        assert_eq!(dst, b"a    ");
        assert_eq!(string_expand(&mut dst, 4, b"abcdef", 8), 3);
        assert_eq!(dst, b"abc");
        assert_eq!(string_expand(&mut dst, 64, b"ab\0cd", 4), 2);
        assert_eq!(dst, b"ab");
        assert_eq!(string_expand(&mut dst, 64, b"\xc3\xa9\t|", 4), 4);
        assert_eq!(dst, b"\xc3\xa9  |");

        let mut column = 0;
        assert_eq!(string_expand_at(&mut dst, 64, b"ab\xc3\xa9", 8, &mut column), 4);
        assert_eq!(column, 3);
        assert_eq!(string_expand_at(&mut dst, 64, b"\t|\x01", 8, &mut column), 3);
        assert_eq!((&dst[..], column), (&b"     | "[..], 10));
        assert_eq!(string_expand_at(&mut dst, 4, "中文".as_bytes(), 8, &mut column), 3);
        assert_eq!(column, 12);
        /* Always makes progress. */
        assert_eq!(string_expand_at(&mut dst, 4, b"\t", 8, &mut 0), 1);

        /* Values computed with the C implementation. */
        assert_eq!(strcmp_numeric(b"v1.10", b"v1.9"), -1);
        assert_eq!(strcmp_numeric(b"v1.9", b"v1.10"), 1);
        assert_eq!(strcmp_numeric(b"v2.0", b"v2.0"), 0);
        assert_eq!(strcmp_numeric(b"abc", b"abd"), -1);
        assert_eq!(strcmp_numeric(b"abc", b"ab"), -1);
        assert_eq!(strcmp_numeric(b"ab", b"abc"), 1);
        assert_eq!(strcmp_numeric(b"v10", b"v9"), -1);
        assert_eq!(strcmp_numeric(b"v1.2.3", b"v1.2.10"), 7);
    }

    #[test]
    fn nformat() {
        let mut buf = BString::new();
        let mut pos = 0;
        assert!(string_format_from!(buf, 8, &mut pos, "%s", "abc"));
        assert!(string_format_from!(buf, 8, &mut pos, "%s", "defgh"));
        assert_eq!(buf, b"abcdefg");
        assert_eq!(pos, 3);
        let mut b2 = b"long message here".to_vec();
        assert_eq!(format_buffer(&mut b2, 8, true), 7);
        assert_eq!(b2, b"long...");
    }

    #[test]
    fn revs() {
        let mut rev = Rev::new();
        string_copy_rev(&mut rev, b"0123456789012345678901234567890123456789abc def");
        assert_eq!(rev.len(), 40);
        let mut v = BString::new();
        string_copy_rev(&mut v, b"abc def");
        assert_eq!(v, b"abc");
        string_copy_rev_from_commit_line(&mut v, b"commit -1234 5678");
        assert_eq!(v, b"1234");
        assert_eq!(string_trim(b"  a b \n"), b"a b");
    }

    #[test]
    fn long_revs() {
        let sha256 = b"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef-more";
        let rev = Rev::from_bytes(sha256);

        /* Cut at SIZEOF_REV - 1, stored out of line, the same bytes for the same id. */
        assert!(rev.is_long());
        assert_eq!(rev.as_bytes(), &sha256[..64]);
        assert_eq!(rev, Rev::from_bytes(&sha256[..64]));
        assert_eq!(rev.long_bytes().as_ptr(), Rev::from_bytes(&sha256[..64]).long_bytes().as_ptr());
        assert_eq!(Rev::from_long_bytes(rev.long_bytes()), rev);
        assert_ne!(rev, Rev::from_bytes(&sha256[..63]));
        assert_ne!(rev, Rev::from_bytes(&sha256[..40]));
        assert_ne!(Rev::from_bytes(&sha256[..40]), rev);

        let mut ids = Vec::new();
        for n in 0..if cfg!(miri) { 300 } else { 5000u32 } {
            ids.push(Rev::from_bytes(format!("{:064x}", n).as_bytes()));
        }
        for (n, id) in ids.iter().enumerate() {
            assert_eq!(id.as_bytes(), format!("{:064x}", n).as_bytes());
        }

        let mut rev = rev;
        rev.set(b"abc");
        assert!(!rev.is_long());
        assert_eq!(rev.as_bytes(), b"abc");
    }
}
