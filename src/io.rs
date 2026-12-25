//! io.c / io.h — child processes, pipes, line reading, encodings, paths.
//!
//! # Reading lines (zero copy)
//!
//! C: `io_get(io, &buf, c, can_read)` points `buf.data` into the io read buffer and writes a
//! NUL over the separator.  Rust:
//!
//! ```ignore
//! while let Some(line) = io_get(&mut io, b'\n', true) {
//!     // line: &mut [u8] — the bytes up to (not including) the separator, in place.
//! }
//! ```
//!
//! * The slice borrows the io's read buffer and is valid until the next `io_get`/`io_done`
//!   on that io.  It is mutable because several C readers edit the line in place.
//! * `buf->size` is `line.len()`.  There is no terminating NUL after the slice, and the line
//!   **may contain NUL bytes** (git `-z` output, `%x00` separators).  Wherever C applied
//!   string functions to `buf->data`, use [`crate::string::cstr`]`(line)` to get the same view
//!   (text before the first NUL).  `io_memchr(buf, data, c)` works on offsets:
//!   [`io_memchr`]`(line, pos, c) -> Option<next_pos>`.
//! * `view.ops.read` receives the line as `Option<&mut [u8]>` (`None` = C `buf == NULL`,
//!   the end-of-data call from `end_update()`).
//! * Encoding conversion (`update_view()`): [`encoding_convert`] does not modify the line; on
//!   success it returns a mutable slice into a shared static conversion buffer which is then
//!   passed to `read` instead (valid until the next conversion).  See its docs for the one
//!   deviation from C (`buf->size` does not count a trailing NUL).
//!
//! `update_view()` therefore looks like:
//!
//! ```ignore
//! let mut pipe = view;                      // V is Copy: borrow the io through a second handle
//! while let Some(mut line) = io_get(&mut pipe.io, b'\n', can_read) {
//!     if let Some(encoding) = encoding {
//!         match encoding_convert(encoding, line) {
//!             Some(converted) => line = converted,
//!             None => report!("Encoding failure"),
//!         }
//!     }
//!     if !(view.ops.read.unwrap())(view, Some(line), false) { ... }
//!     can_read = false;
//! }
//! ```

use std::os::raw::{c_char, c_int};

use crate::string::{cstr, from_cstr, getenv, memchr, strcasecmp, string_ncopy, string_ncopy_do, string_nformat, string_trim, to_cstring, BString, StrBuf};
use crate::tig::{BUFSIZ, ICONV_NONE, SIZEOF_STR};
use crate::util::{detach_mut, Global, StatusCode, SUCCESS};

/// C `errno`.
#[inline]
fn errno() -> i32 {
    unsafe { *libc::__errno_location() }
}

/// C `strcspn(s, reject)` on a byte slice (the end of the slice is the terminating NUL).
#[inline]
fn strcspn(s: &[u8], reject: &[u8]) -> usize {
    match *reject {
        [a] => crate::string::memchr(s, a).unwrap_or(s.len()),
        [a, b] => s.iter().position(|&c| c == a || c == b).unwrap_or(s.len()),
        _ => s.iter().position(|c| reject.contains(c)).unwrap_or(s.len()),
    }
}

/*
 * Encoding conversion.
 */

pub const ENCODING_UTF8: &str = "UTF-8";

const ENCODING_SEP: &[u8] = b": encoding: ";
const CHARSET_SEP: &[u8] = b"; charset=";

/// `struct encoding`: an open iconv conversion *to* UTF-8.  Encodings are cached and never
/// closed, so they are passed around as `&'static Encoding` (C: `struct encoding *`).
pub struct Encoding {
    pub next: Option<&'static Encoding>,
    pub cd: libc::iconv_t,
    pub fromcode: BString,
}

/// `char encoding_arg[]`: `"--encoding=UTF-8"`.
pub const ENCODING_ARG: &str = "--encoding=UTF-8";

/// The current contents of C's mutable `char encoding_arg[]`.
static ENCODING_ARG_VALUE: Global<&'static str> = Global::new(ENCODING_ARG);

/// `encoding_arg` (C global array) as a function, for use in `argv!` templates.
/// `"--encoding=UTF-8"`, or `""` once [`encoding_arg_clear`] was called.
#[inline]
pub fn encoding_arg() -> &'static str {
    *ENCODING_ARG_VALUE.get()
}

/// C `encoding_arg[0] = 0` (options.c `set_encoding()`: a commit encoding is configured, so
/// git must not be asked to re-encode to UTF-8).
pub fn encoding_arg_clear() {
    *ENCODING_ARG_VALUE.get() = "";
}

/// `struct encoding *default_encoding` (set from `i18n.commitencoding`).
pub static DEFAULT_ENCODING: Global<Option<&'static Encoding>> = Global::new(None);

#[inline]
pub fn default_encoding() -> Option<&'static Encoding> {
    *DEFAULT_ENCODING.get()
}

/// `static struct encoding *encodings`: the cache of opened encodings.
static ENCODINGS: Global<Option<&'static Encoding>> = Global::new(None);

/// C `encoding_open(fromcode)`: cached; `None` for an empty or unknown encoding name.
pub fn encoding_open(fromcode: &[u8]) -> Option<&'static Encoding> {
    let fromcode = cstr(fromcode);

    if fromcode.is_empty() {
        return None;
    }

    let mut encoding = *ENCODINGS.get();
    while let Some(e) = encoding {
        if strcasecmp(&e.fromcode, fromcode) == 0 {
            return Some(e);
        }
        encoding = e.next;
    }

    let cfromcode = to_cstring(fromcode);
    let cd = unsafe { libc::iconv_open(c"UTF-8".as_ptr(), cfromcode.as_ptr()) };
    if cd == ICONV_NONE {
        return None;
    }

    let encoding: &'static Encoding = Box::leak(Box::new(Encoding { next: *ENCODINGS.get(), cd, fromcode: fromcode.to_vec() }));
    *ENCODINGS.get() = Some(encoding);

    Some(encoding)
}

/// The C `for (;;) { ret = iconv(...); if (E2BIG) grow; else break; }` loop for one piece of
/// input.  `out[..*outpos]` is the output so far.  Returns iconv's result and its `errno`;
/// the unconverted rest stays in `*inbuf`/`*inlen`.
unsafe fn iconv_grow(cd: libc::iconv_t, inbuf: &mut *mut c_char, inlen: &mut usize, out: &mut Vec<u8>, outpos: &mut usize) -> (usize, i32) {
    loop {
        let mut outbuf = out.as_mut_ptr().add(*outpos) as *mut c_char;
        let mut outlen = out.len() - *outpos;
        let room = outlen;
        let ret = libc::iconv(cd, inbuf, inlen, &mut outbuf, &mut outlen);
        let err = if ret == usize::MAX { errno() } else { 0 };

        *outpos += room - outlen;
        if ret == usize::MAX && err == libc::E2BIG {
            let size = out.len() + BUFSIZ;
            out.resize(size, 0);
        } else {
            return (ret, err);
        }
    }
}

/// C `encoding_convert_string(iconv_cd, buf)`.
///
/// C converts `buf->size + 1` bytes, i.e. the text plus its terminating NUL, in one `iconv`
/// call.  The line slices here carry no terminator, so the text and the NUL are fed to iconv
/// separately (zero copy); an incomplete multibyte sequence at the end of the text is
/// converted together with the NUL, which gives the same result as the single C call.  The
/// converted NUL is not part of the returned slice.
fn encoding_convert_string(iconv_cd: libc::iconv_t, buf: &[u8]) -> Option<&'static mut [u8]> {
    static OUT_BUFFER: Global<Vec<u8>> = Global::new(Vec::new());
    const FAILED: usize = usize::MAX;
    let out = OUT_BUFFER.get();
    let mut outpos = 0;
    let mut inbuf = buf.as_ptr() as *mut c_char;
    let mut inlen = buf.len();
    let (mut ret, mut err) = (0, 0);

    if out.is_empty() {
        out.resize(BUFSIZ * 2, 0);
    }

    unsafe {
        if inlen > 0 {
            (ret, err) = iconv_grow(iconv_cd, &mut inbuf, &mut inlen, out, &mut outpos);
        }

        if ret != FAILED {
            let mut nul = [0u8; 1];
            let mut nulbuf = nul.as_mut_ptr() as *mut c_char;
            let mut nullen = 1;

            (ret, _) = iconv_grow(iconv_cd, &mut nulbuf, &mut nullen, out, &mut outpos);
        } else if err == libc::EINVAL {
            /* Incomplete input at the end of the text: C sees it followed by the NUL. */
            let mut stack = [0u8; 64];
            let mut heap = Vec::new();
            let rest = std::slice::from_raw_parts(inbuf as *const u8, inlen);
            let tail: &mut [u8] = if rest.len() < stack.len() {
                stack[..rest.len()].copy_from_slice(rest);
                &mut stack[..rest.len() + 1]
            } else {
                heap.extend_from_slice(rest);
                heap.push(0);
                &mut heap[..]
            };
            let mut tailbuf = tail.as_mut_ptr() as *mut c_char;
            let mut taillen = tail.len();

            (ret, _) = iconv_grow(iconv_cd, &mut tailbuf, &mut taillen, out, &mut outpos);
        }
    }

    if ret == FAILED {
        return None;
    }

    /* C: buf->size = out_size - outlen, which counts the converted NUL. */
    if outpos > 0 && out[outpos - 1] == 0 {
        outpos -= 1;
    }

    Some(detach_mut(&mut out[..outpos]))
}

/// C `encoding_convert(encoding, &buf)`: convert `buf` to UTF-8.
///
/// Returns `None` on conversion failure (C: false, buffer untouched — the caller keeps using
/// the original line).  On success returns the converted text in a shared static buffer
/// (valid until the next conversion).
///
/// Deviation from C: C converts `size + 1` bytes and afterwards `buf->size` *includes* the
/// converted terminating NUL.  Here the returned slice is just the text.  (The only C code
/// that could observe the difference is `io_memchr()` in `main_read()` with a commit
/// encoding configured, where C then reads one byte past the converted data.)
pub fn encoding_convert(encoding: &Encoding, buf: &[u8]) -> Option<&'static mut [u8]> {
    encoding_convert_string(encoding.cd, buf)
}

/// C `encoding_iconv(iconv_out, string, length)`: convert `string` with an arbitrary iconv
/// descriptor (used for output conversion, `opt_iconv_out`).  Returns the input unchanged on
/// failure.  The result may point into the shared static conversion buffer.
pub fn encoding_iconv<'a>(iconv_out: libc::iconv_t, string: &'a [u8]) -> &'a [u8] {
    /* C works on a strndup() copy, i.e. on the text before the first NUL. */
    match encoding_convert_string(iconv_out, cstr(string)) {
        Some(converted) => converted,
        None => string,
    }
}

/// C `get_path_encoding(path, default_encoding)` (runs `git check-attr` / `file --mime`).
pub fn get_path_encoding(path: &[u8], default_encoding: Option<&'static Encoding>) -> Option<&'static Encoding> {
    let path = cstr(path);
    let check_attr_argv = argv!["git", "check-attr", "encoding", "--", path];
    let mut buf = BString::new();

    /* <path>: encoding: <encoding> */

    if path.is_empty() || !io_run_buf(&check_attr_argv, &mut buf, SIZEOF_STR, None, false) {
        return default_encoding;
    }
    let mut encoding = match bstr::ByteSlice::find(&buf[..], ENCODING_SEP) {
        Some(pos) => pos + ENCODING_SEP.len(),
        None => return default_encoding,
    };

    if &buf[encoding..] == ENCODING_UTF8.as_bytes() || &buf[encoding..] == b"unspecified" || &buf[encoding..] == b"set" {
        let file_argv = argv!["file", "--mime", "--", path];

        if !io_run_buf(&file_argv, &mut buf, SIZEOF_STR, None, false) {
            return default_encoding;
        }
        encoding = match bstr::ByteSlice::find(&buf[..], CHARSET_SEP) {
            Some(pos) => pos + CHARSET_SEP.len(),
            None => return default_encoding,
        };
    }

    encoding_open(&buf[encoding..])
}

/*
 * Path manipulation.
 */

/// `_PATH_DEFPATH` of glibc's `<paths.h>`.
pub const _PATH_DEFPATH: &str = "/usr/bin:/bin";

/// `wordexp_t` of glibc's `<wordexp.h>`.
#[repr(C)]
struct wordexp_t {
    we_wordc: usize,
    we_wordv: *mut *mut c_char,
    we_offs: usize,
}

/// Don't do command substitution.
const WRDE_NOCMD: c_int = 1 << 2;

extern "C" {
    fn wordexp(words: *const c_char, pwordexp: *mut wordexp_t, flags: c_int) -> c_int;
    fn wordfree(pwordexp: *mut wordexp_t);
}

/// C `path_expand(dst, dstlen, src)`: tilde expansion via `wordexp`.  `src` `None` -> false.
pub fn path_expand(dst: &mut BString, dstlen: usize, src: Option<&[u8]>) -> bool {
    let src = match src {
        Some(src) => cstr(src),
        None => return false,
    };

    if src.first() == Some(&b'~') {
        /* constrain wordexp to tilde expansion only */
        let ifs = getenv("IFS").unwrap_or(b" \t\n");
        let mut metachars = BString::new();

        string_format!(metachars, SIZEOF_STR, "%s%s", "/$|&;<>(){}`", ifs);
        let metachar_pos = strcspn(src, &metachars);
        if metachar_pos == src.len() || src[metachar_pos] == b'/' {
            let leading = to_cstring(&src[..metachar_pos]);
            let mut we_result = wordexp_t { we_wordc: 0, we_wordv: std::ptr::null_mut(), we_offs: 0 };

            unsafe {
                if wordexp(leading.as_ptr(), &mut we_result, WRDE_NOCMD) != 0 {
                    return false;
                }
                let word = if we_result.we_wordv.is_null() { None } else { from_cstr(*we_result.we_wordv) };
                string_nformat(dst, dstlen, None, &bformat!("%s%s", word, &src[metachar_pos..]));
                wordfree(&mut we_result);
            }
            return true;
        }
    }

    /* else */
    string_ncopy_do(dst, dstlen, src);
    true
}

/// C `path_search(dst, dstlen, query, colon_path, access_flags)`.
pub fn path_search(dst: &mut BString, dstlen: usize, query: Option<&[u8]>, colon_path: Option<&[u8]>, access_flags: i32) -> bool {
    let mut _colon_path: &[u8] = _PATH_DEFPATH.as_bytes(); /* emulate execlp() */
    let mut test = BString::new();
    let mut elt = BString::new();

    let query = match query {
        Some(query) if !cstr(query).is_empty() => cstr(query),
        _ => return false,
    };

    if query.contains(&b'/') {
        if unsafe { libc::access(to_cstring(query).as_ptr(), access_flags) } != 0 {
            return false;
        }
        string_ncopy_do(dst, dstlen, query);
        return true;
    }

    if let Some(colon_path) = colon_path {
        if !cstr(colon_path).is_empty() {
            _colon_path = cstr(colon_path);
        }
    }

    while !_colon_path.is_empty() {
        let elt_len = strcspn(_colon_path, b":");
        if elt_len > 0 {
            string_ncopy(&mut elt, SIZEOF_STR, &_colon_path[..elt_len]);
        } else {
            string_ncopy(&mut elt, SIZEOF_STR, b".");
        }

        _colon_path = &_colon_path[elt_len..];
        if !_colon_path.is_empty() {
            _colon_path = &_colon_path[1..];
        }

        string_format!(test, SIZEOF_STR, "%s/%s", elt, query);
        if unsafe { libc::access(to_cstring(&test).as_ptr(), access_flags) } == 0 {
            string_ncopy_do(dst, dstlen, &test);
            return true;
        }
    }
    false
}

/*
 * Executing external commands.
 */

/* enum io_flags */
/// Forward stdin from parent process to child.
pub const IO_RD_FORWARD_STDIN: i32 = 1 << 0;
/// Redirect stderr to stdin.
pub const IO_RD_WITH_STDERR: i32 = 1 << 1;

/// `enum io_type`.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IoType {
    /// Execute command in the background.
    IO_BG,
    /// Execute command with same std{in,out,err}.
    IO_FG,
    /// Read only fork+exec IO.
    IO_RD,
    /// Read only fork+exec IO with input pipe.
    IO_RP,
    /// Write only fork+exec IO.
    IO_WR,
    /// Append fork+exec output to file.
    IO_AP,
}
pub use IoType::*;

/// Size of the read buffer of a stream.  C reads in `BUFSIZ` (8k) chunks; a full pipe holds
/// 64k on Linux, so this drains it with one `read(2)`.  Only the number of system calls
/// differs: records are still handed out one by one and nothing is read while complete
/// records are buffered.  The first allocation is `BUFSIZ` like in C: most runs return a few
/// lines, and a buffer that is used once costs its size in resident memory.  The buffer
/// gets this size once [`IO_STREAM_SIZE`] bytes have been read.
const IO_BUFSIZE: usize = 8 * BUFSIZ;

/// The amount of output after which a run counts as a bulk stream (`git log`, a big diff).
const IO_STREAM_SIZE: usize = 1024 * 1024;

/// `struct io`.
#[derive(Debug)]
pub struct Io {
    /// Pipe end for reading or writing.
    pub pipe: i32,
    /// PID of spawned process.
    pub pid: libc::pid_t,
    /// Error status.
    pub error: i32,
    /// Read buffer; `buf.len()` is the C `bufalloc`.
    pub buf: Vec<u8>,
    /// Buffer content size (unread bytes starting at `bufpos`).
    pub bufsize: usize,
    /// Current buffer position (offset into `buf`; C: pointer).
    pub bufpos: usize,
    /// Has end of file been reached.
    pub eof: bool,
    /// Status exit code (C: `int status:8`).
    pub status: i8,
    /// Not in C: the separator the unread bytes were last searched for and how many of them
    /// (counted from `bufpos`) are known not to contain it, so that a record arriving in
    /// several reads is not searched again from its start.
    scan_sep: u8,
    scanned: usize,
    /// Not in C: number of bytes read so far (decides when the read buffer gets its full
    /// size, see [`IO_BUFSIZE`]).
    nread: usize,
    /// Not in C: how [`io_can_read`] waits for this reader (see [`io_wait_readable`]).
    wait: IoWait,
}

/// Wait strategy state of one [`Io`] (see [`io_wait_readable`]).
#[derive(Clone, Copy, Debug)]
struct IoWait {
    /// Capacity of the pipe: 0 not asked yet, -1 not a pipe.
    pipe_cap: i32,
    /// Consecutive reads that found only a little data, i.e. tig is keeping up with a
    /// writer that trickles its output.
    small_reads: u32,
    /// Coalescing: sleep to the end of the 500 us period instead of to the next write.
    coalesce: bool,
    /// `CLOCK_MONOTONIC` ns before which coalescing must not be (re)entered.
    hold_until: i64,
    /// Consecutive waits that ended with data (or end of file) on the pipe.
    streak: u32,
    /// The last wait was an idle wait that ran into its bound (see [`io_idle_begin`]).
    idle: bool,
}

impl IoWait {
    const fn new() -> IoWait {
        IoWait { pipe_cap: 0, small_reads: 0, coalesce: false, hold_until: 0, streak: 0, idle: false }
    }
}

impl Io {
    /// The state after C `io_init()`: everything zero, `pipe == -1`.
    pub const fn new() -> Io {
        Io { pipe: -1, pid: 0, error: 0, buf: Vec::new(), bufsize: 0, bufpos: 0, eof: false, status: 0, scan_sep: 0, scanned: 0, nread: 0, wait: IoWait::new() }
    }
}

impl Default for Io {
    fn default() -> Io {
        Io::new()
    }
}

/// `io_read_fn`: `read_property(name, value)` (C passes the lengths separately and a
/// `void *data`; capture state in the closure instead).
pub type IoReadFn<'a> = &'a mut dyn FnMut(&[u8], &[u8]) -> StatusCode;

/// C `io_init(io)`.  (The old read buffer, if any, is freed.)
fn io_init(io: &mut Io) {
    *io = Io::new();
}

/// C `io_open(io, fmt, ...)` with the name already formatted (see `io_open!`): open a file
/// for reading, or dup stdin when `name` is empty.
pub fn io_open(io: &mut Io, name: &[u8]) -> bool {
    io_init(io);

    /* FORMAT_BUFFER(name, sizeof(name), ...) */
    if name.len() >= SIZEOF_STR {
        io.error = libc::ENAMETOOLONG;
        return false;
    }

    let name = cstr(name);
    io.pipe = unsafe {
        if !name.is_empty() {
            libc::open(to_cstring(name).as_ptr(), libc::O_RDONLY)
        } else {
            libc::dup(libc::STDIN_FILENO)
        }
    };
    if io.pipe == -1 {
        io.error = errno();
    }
    io.pipe != -1
}

/// C `io_from_string(io, str)`: an io at EOF whose buffer holds `str`.
pub fn io_from_string(io: &mut Io, str: &[u8]) -> bool {
    let str = cstr(str);
    let len = str.len();

    io_init(io);

    /* One spare byte for the NUL that C's strcpy() writes. */
    io.buf.reserve_exact(len + 1);
    io.buf.extend_from_slice(str);
    io.buf.push(0);

    io.bufsize = len;
    io.bufpos = 0;
    io.eof = true;

    true
}

pub fn io_kill(io: &mut Io) -> bool {
    io.pid == 0 || unsafe { libc::kill(io.pid, libc::SIGKILL) } != -1
}

/// C `io_done(io)`: close, free the buffer, reap the child; true if it exited with 0.
pub fn io_done(io: &mut Io) -> bool {
    let pid = io.pid;

    if io.pipe != -1 {
        unsafe { libc::close(io.pipe) };
    }
    io_init(io);

    while pid > 0 {
        let mut status: c_int = 0;
        let waiting = unsafe { libc::waitpid(pid, &mut status, 0) };

        if waiting < 0 {
            if errno() == libc::EINTR {
                continue;
            }
            io.error = errno();
            return false;
        }

        io.status = if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) as i8 } else { 0 };

        return waiting == pid && !libc::WIFSIGNALED(status) && io.status == 0;
    }

    true
}

/// The `$TIG_TRACE` file name of C `open_trace()` (`static const char *trace_file`), looked
/// up once; `None` when tracing is off (unset or empty).
fn trace_file() -> Option<&'static std::ffi::CStr> {
    static TRACE_FILE: Global<Option<Option<std::ffi::CString>>> = Global::new(None);

    TRACE_FILE
        .get()
        .get_or_insert_with(|| match getenv("TIG_TRACE") {
            Some(trace_file) if !trace_file.is_empty() => Some(to_cstring(trace_file)),
            _ => None,
        })
        .as_deref()
}

/// C `open_trace(devnull, argv)`, the part that runs in the forked child: append the command
/// line (`trace_line`, every argument followed by a blank, then a newline — assembled by
/// the parent before forking) to the trace file and return its fd, which becomes the
/// child's stderr.  Only async-signal-safe calls.
unsafe fn open_trace(devnull: c_int, trace: Option<(&std::ffi::CStr, &[u8])>) -> c_int {
    if let Some((trace_file, trace_line)) = trace {
        let fd = libc::open(trace_file.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_APPEND, 0o666 as libc::c_uint);
        let mut written = 0;

        libc::flock(fd, libc::LOCK_EX);
        while written < trace_line.len() {
            let size = libc::write(fd, trace_line.as_ptr().add(written) as *const libc::c_void, trace_line.len() - written);

            if size == -1 {
                break;
            }
            written += size as usize;
        }
        if written < trace_line.len() {
            libc::flock(fd, libc::LOCK_UN);
            libc::close(fd);
            return devnull;
        }

        libc::flock(fd, libc::LOCK_UN);
        return fd;
    }

    devnull
}

/// C `io_trace(fmt, ...)` with the text already formatted (see `io_trace!`): append to the
/// `$TIG_TRACE` file; false when tracing is off.
pub fn io_trace(msg: &[u8]) -> bool {
    /* C: static FILE *trace_out, intentionally leaked; fopen(trace_file, "a"). */
    static TRACE_OUT: Global<c_int> = Global::new(-1);
    let trace_out = TRACE_OUT.get();

    if *trace_out == -1 {
        if let Some(trace_file) = getenv("TIG_TRACE") {
            *trace_out = unsafe { libc::open(to_cstring(trace_file).as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND, 0o666 as libc::c_uint) };
        }
        if *trace_out == -1 {
            return false;
        }
    }

    /* vfprintf() + fflush() */
    let mut written = 0;
    while written < msg.len() {
        let size = unsafe { libc::write(*trace_out, msg.as_ptr().add(written) as *const libc::c_void, msg.len() - written) };

        if size < 0 {
            if errno() == libc::EINTR {
                continue;
            }
            return false;
        }
        written += size as usize;
    }

    true
}

extern "C" {
    static environ: *const *const c_char;
}

/// What the child of [`io_exec`] needs between its creation and `execvp()`.
struct ChildSetup<'a> {
    type_: IoType,
    custom: i32,
    pipefds: [c_int; 2],
    read_from_stdin: bool,
    read_with_stderr: bool,
    trace: Option<(&'a std::ffi::CStr, &'a [u8])>,
    /// Directory to change to, or null.
    cdir: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
    /// The signal mask of the parent before it blocked everything for the spawn.
    sigmask: libc::sigset_t,
}

/// The process environment after `putenv()` of each of `vars` (`NAME=value` replaces or
/// appends, a bare `NAME` removes), as a NULL-terminated vector for `execvpe()`.
unsafe fn environ_with(vars: &[std::ffi::CString]) -> Vec<*const c_char> {
    let mut env: Vec<*const c_char> = Vec::new();
    let mut entry = environ;

    while !entry.is_null() && !(*entry).is_null() {
        env.push(*entry);
        entry = entry.add(1);
    }
    for var in vars {
        let bytes = var.as_bytes();
        let name_len = bytes.iter().position(|&c| c == b'=').unwrap_or(bytes.len());
        let name = &bytes[..name_len];
        let same_name = |entry: *const c_char| {
            let entry = std::ffi::CStr::from_ptr(entry).to_bytes();
            entry.len() > name_len && &entry[..name_len] == name && entry[name_len] == b'='
        };

        if name_len == bytes.len() {
            env.retain(|&entry| !same_name(entry));
        } else if let Some(pos) = env.iter().position(|&entry| same_name(entry)) {
            env[pos] = var.as_ptr();
        } else {
            env.push(var.as_ptr());
        }
    }
    env.push(std::ptr::null());
    env
}

/// The child side of C `io_exec()`: wire up the standard descriptors, change directory and
/// exec.  Runs in the address space of the suspended parent (see [`spawn_child`]): system
/// calls only, nothing that allocates or touches shared state.
unsafe fn child_exec(setup: &ChildSetup) -> ! {
    let ChildSetup { type_, custom, pipefds, read_from_stdin, read_with_stderr, .. } = *setup;

    if type_ != IO_FG {
        let devnull = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
        let mut readfd = if type_ == IO_WR {
            pipefds[0]
        } else if type_ == IO_RP {
            custom
        } else {
            devnull
        };
        let writefd = if type_ == IO_RD || type_ == IO_RP || type_ == IO_AP { pipefds[1] } else { devnull };
        let errorfd = open_trace(devnull, setup.trace);

        /* Inject stdin given on the command line. */
        if read_from_stdin {
            readfd = libc::dup(libc::STDIN_FILENO);
        }

        libc::dup2(readfd, libc::STDIN_FILENO);
        libc::dup2(writefd, libc::STDOUT_FILENO);
        if read_with_stderr {
            libc::dup2(writefd, libc::STDERR_FILENO);
        } else {
            libc::dup2(errorfd, libc::STDERR_FILENO);
        }

        if devnull != errorfd {
            libc::close(errorfd);
        }
        libc::close(devnull);
        if pipefds[0] != -1 {
            libc::close(pipefds[0]);
        }
        if pipefds[1] != -1 {
            libc::close(pipefds[1]);
        }
    } else if custom != -1 {
        libc::dup2(custom, libc::STDIN_FILENO);
        libc::close(custom);
    }

    if !setup.cdir.is_null() && libc::chdir(setup.cdir) == -1 {
        libc::_exit(errno());
    }

    /* C: signal(SIGHUP/SIGINT/SIGPIPE, SIG_DFL), which also undoes an inherited SIG_IGN.
     * Every other signal the parent catches goes back to the default as well (exec would do
     * that anyway): once the mask is restored a handler must not run in this child, which
     * still shares the parent's memory. */
    libc::signal(libc::SIGHUP, libc::SIG_DFL);
    libc::signal(libc::SIGINT, libc::SIG_DFL);
    libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    for sig in 1..=64 {
        let mut action: libc::sigaction = std::mem::zeroed();

        if libc::sigaction(sig, std::ptr::null(), &mut action) == 0 && action.sa_sigaction != libc::SIG_DFL && action.sa_sigaction != libc::SIG_IGN {
            libc::signal(sig, libc::SIG_DFL);
        }
    }
    libc::sigprocmask(libc::SIG_SETMASK, &setup.sigmask, std::ptr::null_mut());

    if (*setup.argv).is_null() {
        /* No command at all: C would crash inside execvp(NULL). */
        *libc::__errno_location() = libc::EFAULT;
    } else {
        libc::execvpe(*setup.argv, setup.argv, setup.envp);
    }

    libc::close(libc::STDOUT_FILENO);
    libc::_exit(errno());
}

extern "C" fn child_main(arg: *mut libc::c_void) -> c_int {
    unsafe { child_exec(&*(arg as *const ChildSetup)) }
}

/// Stack of the child between its creation and `execvpe()`, which builds the candidate
/// paths of the `$PATH` search on the stack (at most `PATH_MAX + NAME_MAX`).
const CHILD_STACK_SIZE: usize = 12 * 1024;

/// C: `fork()`.  The child is created the way `vfork()`/`posix_spawn()` do it
/// (`CLONE_VM | CLONE_VFORK`): it borrows the address space of the parent, which sleeps
/// until the child has called `execve()` or `_exit()`.  Nothing is copied: no page tables
/// (a `fork()` of tig costs more than everything else the parent does for a short git
/// command) and no copy-on-write faults in the parent afterwards.  For the outside the
/// result is the same as a fork: a child process doing the same system calls.
///
/// The child runs [`child_exec`] on a buffer in this frame, i.e. on the parent's stack
/// below everything that is in use (as with `vfork()`, but in a frame of its own), with
/// all signals blocked until the handlers are reset.
#[inline(never)]
unsafe fn spawn_child(setup: &mut ChildSetup) -> libc::pid_t {
    let mut stack = std::mem::MaybeUninit::<[u8; CHILD_STACK_SIZE]>::uninit();
    let top = (std::hint::black_box(stack.as_mut_ptr()) as usize + CHILD_STACK_SIZE) & !15;
    let mut all: libc::sigset_t = std::mem::zeroed();

    libc::sigfillset(&mut all);
    libc::sigprocmask(libc::SIG_BLOCK, &all, &mut setup.sigmask);
    let pid = libc::clone(child_main, top as *mut libc::c_void, libc::CLONE_VM | libc::CLONE_VFORK | libc::SIGCHLD, setup as *mut ChildSetup as *mut libc::c_void);
    let error = errno();
    libc::sigprocmask(libc::SIG_SETMASK, &setup.sigmask, std::ptr::null_mut());
    *libc::__errno_location() = error;
    pid
}

/// C `io_exec(io, type, dir, env, argv, custom)`.
///
/// * `dir`: `None` = C `NULL`.  NB the C special case `dir == argv[0]` (open file
///   `dir + argv[1]`) must be kept.
/// * `env`: extra `NAME=value` strings for the child (`&[]` = C `NULL`).
/// * `custom`: `IO_RD_*` flags for `IO_RD`, an fd for `IO_RP`/`IO_AP`/`IO_FG` (-1 = none).
pub fn io_exec<S: AsRef<[u8]>>(io: &mut Io, type_: IoType, dir: Option<&[u8]>, env: &[BString], argv: &[S], custom: i32) -> bool {
    let mut pipefds: [c_int; 2] = [-1, -1];
    let read_from_stdin = type_ == IO_RD && (custom & IO_RD_FORWARD_STDIN) != 0;
    let read_with_stderr = type_ == IO_RD && (custom & IO_RD_WITH_STDERR) != 0;
    let dir = dir.map(cstr);

    io_init(io);

    if let (Some(dir), Some(arg0)) = (dir, argv.first()) {
        if dir == cstr(arg0.as_ref()) {
            return io_open!(io, "%s%s", dir, argv.get(1).map(|arg| arg.as_ref()));
        }
    }

    /*
     * Everything the child needs is prepared before forking, so that the child only makes
     * system calls: the NUL-terminated argument vector, the directory, the environment
     * strings and the trace line.
     */
    let mut arg_data: Vec<u8> = Vec::with_capacity(argv.iter().map(|arg| arg.as_ref().len() + 1).sum());
    let mut arg_ptrs: Vec<*const c_char> = Vec::with_capacity(argv.len() + 1);
    for arg in argv {
        arg_data.extend_from_slice(cstr(arg.as_ref()));
        arg_data.push(0);
    }
    {
        let mut pos = 0;
        for arg in argv {
            arg_ptrs.push(unsafe { arg_data.as_ptr().add(pos) } as *const c_char);
            pos += cstr(arg.as_ref()).len() + 1;
        }
        arg_ptrs.push(std::ptr::null());
    }
    let cdir = match dir {
        Some(dir) if !dir.is_empty() => Some(to_cstring(dir)),
        _ => None,
    };
    let cenv: Vec<std::ffi::CString> = env.iter().filter(|var| !cstr(var).is_empty()).map(|var| to_cstring(var)).collect();
    let trace_line = if type_ != IO_FG && trace_file().is_some() {
        let mut line: Vec<u8> = Vec::with_capacity(arg_data.len() + 1);
        for arg in argv {
            line.extend_from_slice(cstr(arg.as_ref()));
            line.push(b' ');
        }
        line.push(b'\n');
        line
    } else {
        Vec::new()
    };
    let trace = trace_file().map(|trace_file| (trace_file, &trace_line[..]));

    if (type_ == IO_RD || type_ == IO_RP || type_ == IO_WR) && unsafe { libc::pipe(pipefds.as_mut_ptr()) } < 0 {
        io.error = errno();
        return false;
    } else if type_ == IO_AP {
        pipefds[1] = custom;
    }

    let parent_end = (type_ == IO_WR) as usize;
    let child_end = (type_ != IO_WR) as usize;

    /* putenv() in the child, done ahead: the environment the child execs with. */
    let child_env: Vec<*const c_char> = if cenv.is_empty() { Vec::new() } else { unsafe { environ_with(&cenv) } };
    let mut setup = ChildSetup {
        type_,
        custom,
        pipefds,
        read_from_stdin,
        read_with_stderr,
        trace,
        cdir: cdir.as_ref().map_or(std::ptr::null(), |cdir| cdir.as_ptr()),
        argv: arg_ptrs.as_ptr(),
        envp: if cenv.is_empty() { unsafe { environ } } else { child_env.as_ptr() },
        sigmask: unsafe { std::mem::zeroed() },
    };

    io.pid = unsafe { spawn_child(&mut setup) };
    if io.pid == -1 {
        io.error = errno();
    }
    if pipefds[child_end] != -1 {
        unsafe { libc::close(pipefds[child_end]) };
    }
    if io.pid != -1 {
        io.pipe = pipefds[parent_end];
        return true;
    }

    if pipefds[parent_end] != -1 {
        unsafe { libc::close(pipefds[parent_end]) };
    }
    false
}

pub fn io_run<S: AsRef<[u8]>>(io: &mut Io, type_: IoType, dir: Option<&[u8]>, env: &[BString], argv: &[S]) -> bool {
    io_exec(io, type_, dir, env, argv, 0)
}

/// C `io_complete(type, argv, dir, fd)`.
fn io_complete<S: AsRef<[u8]>>(type_: IoType, argv: &[S], dir: Option<&[u8]>, fd: i32) -> bool {
    let mut io = Io::new();

    io_exec(&mut io, type_, dir, &[], argv, fd) && io_done(&mut io)
}

pub fn io_run_bg<S: AsRef<[u8]>>(argv: &[S], dir: Option<&[u8]>) -> bool {
    io_complete(IO_BG, argv, dir, -1)
}

pub fn io_run_fg<S: AsRef<[u8]>>(argv: &[S], dir: Option<&[u8]>, fd: i32) -> bool {
    io_complete(IO_FG, argv, dir, fd)
}

pub fn io_run_append<S: AsRef<[u8]>>(argv: &[S], fd: i32) -> bool {
    io_complete(IO_AP, argv, None, fd)
}

#[inline]
pub fn io_eof(io: &Io) -> bool {
    io.eof
}

#[inline]
pub fn io_error(io: &Io) -> i32 {
    io.error
}

/// C `io_strerror(io)`: `strerror(io->error)` as bytes.
#[cold]
#[inline(never)]
pub fn io_strerror(io: &Io) -> BString {
    unsafe { crate::string::from_cstr(libc::strerror(io.error)).unwrap_or(b"").to_vec() }
}

/// Timer shared by all bounded waits of [`io_can_read`] (see there).
struct WaitTimer {
    /// 0: not created yet, -1: unavailable (plain timeouts are used), else the timerfd.
    fd: i32,
    /// `CLOCK_MONOTONIC` time in ns at which the timer fires; 0 when it is not armed.
    deadline: i64,
}

static WAIT_TIMER: Global<WaitTimer> = Global::new(WaitTimer { fd: 0, deadline: 0 });

/// The bounded wait of `io_can_read()` (C: `select()` with a 500 us timeout).
const IO_WAIT_NSEC: i64 = 500 * 1000;

fn wait_timer_fd(timer: &mut WaitTimer) -> i32 {
    if timer.fd == 0 {
        timer.fd = -1;
        unsafe {
            let fd = libc::timerfd_create(libc::CLOCK_MONOTONIC, libc::TFD_CLOEXEC | libc::TFD_NONBLOCK);

            if fd >= 0 {
                /* Keep the low descriptor numbers exactly as they are without the timer. */
                let high = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 1000);

                if high >= 0 {
                    libc::close(fd);
                    timer.fd = high;
                } else {
                    libc::close(fd);
                }
            }
        }
    }
    timer.fd
}

/// Reads below `capacity / IO_SMALL_READ_DIV` count as "the writer trickles".
const IO_SMALL_READ_DIV: i32 = 16;
/// Most descriptors an idle wait watches besides the pipe itself.
const IO_IDLE_FDS: usize = 7;
/// Bound of an idle wait.
const IO_IDLE_WAIT_NSEC: i64 = 10 * 1000 * 1000;

/// What [`io_can_read`] may sleep on once a pipe has been silent for the 500 us of C.
struct IdleWait {
    enabled: bool,
    count: usize,
    fds: [c_int; IO_IDLE_FDS],
}

static IDLE_WAIT: Global<IdleWait> = Global::new(IdleWait { enabled: false, count: 0, fds: [-1; IO_IDLE_FDS] });

/// Declare that until [`io_idle_end`] the caller does nothing but serve `fds` (the pipes of
/// all loading views and, when keys are read, the terminal) and checks the clock no finer
/// than seconds.
///
/// C polls each loading view with a 500 us `select()`, 2000 wake-ups a second for as long
/// as git computes without printing (`git blame`, `git log --topo-order`: seconds).  With
/// this declaration a bounded wait that found nothing goes on sleeping, up to
/// `IO_IDLE_WAIT_NSEC` a time, on *all* the descriptors: whatever the loop would have
/// noticed in its next rounds -- output or the end of any command, a key -- still ends the
/// wait at once, and the time-driven updates (the seconds in the title of a loading view,
/// periodic refresh) are at most 10 ms late.  Too many descriptors: plain C behaviour.
pub fn io_idle_begin(fds: &[c_int]) {
    let idle = IDLE_WAIT.get();

    idle.enabled = fds.len() <= IO_IDLE_FDS;
    idle.count = 0;
    if idle.enabled {
        idle.fds[..fds.len()].copy_from_slice(fds);
        idle.count = fds.len();
    }
}

/// End of the loop round declared with [`io_idle_begin`].
pub fn io_idle_end() {
    IDLE_WAIT.get().enabled = false;
}

/// The descriptor of a running command's pipe (`-1`: none).
#[inline]
pub fn io_pipe_fd(io: &Io) -> c_int {
    io.pipe
}

/// Number of consecutive waits that found data after which the shared timer replaces the
/// per-call timeout.
const IO_TIMER_AFTER: u32 = 8;
/// Number of consecutive small reads after which the waits are coalesced.
const IO_COALESCE_AFTER: u32 = 32;
/// After the writer nearly filled the pipe during a coalesced wait: no coalescing for 100 ms.
const IO_COALESCE_HOLD_NSEC: i64 = 100 * 1000 * 1000;

#[inline]
fn pollin_ready(revents: libc::c_short) -> bool {
    /* What select() reports in the read set: data, end of file or an error. */
    revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0
}

/// Wait for the pipe of `io` to become readable, at most until the shared timer fires
/// (C: `select()` on the pipe with a 500 us timeout).  `None`: no timerfd.
///
/// A loading view asks "is there data within 500 us?" once per chunk of git output.  `git
/// log` flushes after every commit, so that is tens of thousands of times per second, and
/// nearly every time the reader has to sleep for a few microseconds.  Two things make these
/// sleeps expensive:
///
/// * a timeout passed to `select()`/`poll()` arms and cancels a high-resolution kernel
///   timer on every sleep.  Instead one timerfd is armed for the 500 us and polled together
///   with the pipe (without a timeout) until it has fired: the wait has the same bound, but
///   the timer is programmed once per 500 us instead of once per sleep;
/// * every write of the child has to wake the sleeping reader, which costs the *child* more
///   than producing the output (git needs ~1.7x as long with a reader that sleeps between
///   its writes).  Once the output has turned out to be a trickle (many consecutive small
///   reads), the wait is *coalesced*: it sleeps until the 500 us period is over -- or the
///   writer closes the pipe -- and then takes whatever has accumulated.  The first data of a
///   load, a writer that pauses and the end of the output are handled without that delay,
///   and a writer fast enough to fill the pipe within the period switches coalescing off.
///
/// All of that only pays while data keeps arriving.  A wait that runs into its bound (git
/// still computing, e.g. the first second of `git blame`) costs two system calls with the
/// timer -- arm, poll -- and one with a timeout, exactly like C.  So the timer is only used
/// after `IO_TIMER_AFTER` consecutive waits that found something, and dropped again by the
/// first one that did not; short commands never create it.
fn io_wait_readable(io: &mut Io) -> Option<bool> {
    if io.wait.streak < IO_TIMER_AFTER {
        let idle = IDLE_WAIT.get();

        if !(idle.enabled && io.wait.idle) {
            let mut fds = libc::pollfd { fd: io.pipe, events: libc::POLLIN, revents: 0 };
            let ts = libc::timespec { tv_sec: 0, tv_nsec: IO_WAIT_NSEC };
            let readable = unsafe { libc::ppoll(&mut fds, 1, &ts, std::ptr::null()) } > 0 && pollin_ready(fds.revents);

            io.wait.streak = if readable { io.wait.streak + 1 } else { 0 };
            if readable || !idle.enabled {
                io.wait.idle = false;
                return Some(readable);
            }
        }

        /* Nothing within the 500 us: sleep on, but on everything the caller's loop serves. */
        let mut fds = [libc::pollfd { fd: io.pipe, events: libc::POLLIN, revents: 0 }; IO_IDLE_FDS + 1];
        let mut count = 1;

        for &fd in &idle.fds[..idle.count] {
            if fd != io.pipe {
                fds[count].fd = fd;
                count += 1;
            }
        }
        let ts = libc::timespec { tv_sec: 0, tv_nsec: IO_IDLE_WAIT_NSEC };
        let ready = unsafe { libc::ppoll(fds.as_mut_ptr(), count as libc::nfds_t, &ts, std::ptr::null()) };
        let readable = ready > 0 && pollin_ready(fds[0].revents);

        /* Only a wait that ran into its bound is continued by the next call; after anything
         * else (another descriptor, a signal) the next call starts like C again. */
        io.wait.idle = ready == 0;
        io.wait.streak = readable as u32;
        return Some(readable);
    }

    let timer = WAIT_TIMER.get();
    let tfd = wait_timer_fd(timer);

    if tfd < 0 {
        return None;
    }
    let pipe = io.pipe;
    let wait = &mut io.wait;

    unsafe {
        let mut now: libc::timespec = std::mem::zeroed();

        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now);
        let now = now.tv_sec as i64 * 1_000_000_000 + now.tv_nsec as i64;

        if wait.pipe_cap == 0 {
            let cap = libc::fcntl(pipe, libc::F_GETPIPE_SZ);

            wait.pipe_cap = if cap > 0 { cap } else { -1 };
        }
        if !wait.coalesce && wait.small_reads >= IO_COALESCE_AFTER && wait.pipe_cap >= 16 * 4096 && now >= wait.hold_until {
            wait.coalesce = true;
        }

        let mut fds = [libc::pollfd { fd: pipe, events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: tfd, events: libc::POLLIN, revents: 0 }];

        if wait.coalesce {
            /* Anything there already?  Then there is nothing to wait for. */
            if libc::poll(fds.as_mut_ptr(), 1, 0) > 0 && pollin_ready(fds[0].revents) {
                return Some(true);
            }
        }

        if timer.deadline == 0 || now >= timer.deadline {
            let spec = libc::itimerspec {
                it_interval: libc::timespec { tv_sec: 0, tv_nsec: 0 },
                it_value: libc::timespec { tv_sec: 0, tv_nsec: IO_WAIT_NSEC },
            };

            if libc::timerfd_settime(tfd, 0, &spec, std::ptr::null_mut()) != 0 {
                timer.deadline = 0;
                wait.coalesce = false;
                return None;
            }
            timer.deadline = now + IO_WAIT_NSEC;
        }

        if wait.coalesce {
            /* Sleep until the period is over or the writer hangs up; writes do not wake. */
            fds[0].events = 0;
            fds[0].revents = 0;
            let ready = libc::poll(fds.as_mut_ptr(), 2, -1);

            if ready > 0 && fds[1].revents != 0 {
                timer.deadline = 0;
            }
            fds[0].events = libc::POLLIN;
            fds[0].revents = 0;
            let readable = libc::poll(fds.as_mut_ptr(), 1, 0) > 0 && pollin_ready(fds[0].revents);

            if !readable && ready > 0 {
                /* The writer paused: wait for its next write itself. */
                wait.coalesce = false;
                wait.small_reads = 0;
                wait.streak = 0;
            }
            return Some(readable);
        }

        if libc::poll(fds.as_mut_ptr(), 2, -1) <= 0 {
            return Some(false);
        }
        if fds[1].revents != 0 {
            timer.deadline = 0;
        }
        let readable = pollin_ready(fds[0].revents);

        if !readable {
            wait.streak = 0;
        }
        Some(readable)
    }
}

/// Bookkeeping for [`io_wait_readable`]: a `read()` of the pipe returned `size` bytes.
#[inline]
fn io_wait_note_read(io: &mut Io, size: usize) {
    let wait = &mut io.wait;

    if wait.pipe_cap <= 0 {
        return;
    }
    if wait.coalesce {
        if size >= wait.pipe_cap as usize / 2 {
            /* The writer is too fast for a pipe-ful per period: do not make it block. */
            let mut now: libc::timespec = unsafe { std::mem::zeroed() };

            unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
            wait.coalesce = false;
            wait.small_reads = 0;
            wait.hold_until = now.tv_sec as i64 * 1_000_000_000 + now.tv_nsec as i64 + IO_COALESCE_HOLD_NSEC;
        }
    } else if size < (wait.pipe_cap / IO_SMALL_READ_DIV) as usize {
        wait.small_reads += 1;
    } else {
        wait.small_reads = 0;
    }
}

pub fn io_can_read(io: &mut Io, can_block: bool) -> bool {
    if !can_block && io.pipe >= 0 {
        if let Some(readable) = io_wait_readable(io) {
            return readable;
        }
    }

    if io.pipe < 0 || io.pipe as usize >= libc::FD_SETSIZE {
        /* Outside of what an fd_set can hold (undefined behaviour in C): same question,
         * asked with ppoll(). */
        let mut fds = libc::pollfd { fd: io.pipe, events: libc::POLLIN, revents: 0 };
        let ts = libc::timespec { tv_sec: 0, tv_nsec: 500 * 1000 };

        return unsafe { libc::ppoll(&mut fds, 1, if can_block { std::ptr::null() } else { &ts }, std::ptr::null()) } > 0;
    }

    unsafe {
        let mut tv = libc::timeval { tv_sec: 0, tv_usec: 500 };
        let mut fds: libc::fd_set = std::mem::zeroed();

        libc::FD_ZERO(&mut fds);
        libc::FD_SET(io.pipe, &mut fds);

        libc::select(io.pipe + 1, &mut fds, std::ptr::null_mut(), std::ptr::null_mut(), if can_block { std::ptr::null_mut() } else { &mut tv }) > 0
    }
}

/// C `io_read()` on a raw destination, so that [`io_get_line`] can read straight into the
/// io's own buffer.
unsafe fn io_read_raw(io: &mut Io, buf: *mut u8, bufsize: usize) -> isize {
    loop {
        let readsize = libc::read(io.pipe, buf as *mut libc::c_void, bufsize);

        if readsize < 0 && (errno() == libc::EAGAIN || errno() == libc::EINTR) {
            continue;
        } else if readsize == -1 {
            io.error = errno();
        } else if readsize == 0 {
            io.eof = true;
        } else {
            io_wait_note_read(io, readsize as usize);
        }
        return readsize;
    }
}

/// C `io_read(io, buf, bufsize)`: one `read(2)` (retrying on EINTR/EAGAIN); sets
/// `io.eof`/`io.error`.
pub fn io_read(io: &mut Io, buf: &mut [u8]) -> isize {
    unsafe { io_read_raw(io, buf.as_mut_ptr(), buf.len()) }
}

/// C `if (lineno) (*lineno)++;`.
///
/// The counter is updated in place, right away and through a raw pointer, because the C
/// `read_property` callbacks read it through their `data` pointer while the load is running
/// (`config->lineno` in options.c).
#[inline]
fn io_count_line(lineno: *mut usize) {
    if !lineno.is_null() {
        unsafe { lineno.write_volatile(lineno.read_volatile() + 1) };
    }
}

/// Replace the read buffer (whose unread bytes start at offset 0) by one of `bufalloc` bytes.
///
/// A fresh zeroed allocation instead of `Vec::resize`: the allocator hands out new memory
/// without writing to it, so the part of the buffer that no `read(2)` ever fills costs
/// neither a `memset` nor resident pages.
#[cold]
#[inline(never)]
fn io_grow_buf(io: &mut Io, bufalloc: usize) {
    let mut buf = vec![0u8; bufalloc];

    buf[..io.bufsize].copy_from_slice(&io.buf[..io.bufsize]);
    io.buf = buf;
}

/// C `io_get_line(io, buf, c, lineno, can_read, eol_char)`.  Returns the record as
/// `(start, end)` offsets into `io.buf` (C: `buf->data`, `buf->data + buf->size`).
fn io_get_line(io: &mut Io, c: u8, lineno: *mut usize, can_read: bool, eol_char: u8) -> Option<(usize, usize)> {
    if io.scan_sep != c {
        io.scan_sep = c;
        io.scanned = 0;
    }

    loop {
        if io.bufsize > 0 {
            let start = io.bufpos;
            let end = start + io.bufsize;
            let mut eol = memchr(&io.buf[start + io.scanned..end], c).map(|pos| start + io.scanned + pos);

            if eol_char != 0 {
                while let Some(pos) = eol {
                    if !(start < pos && io.buf[pos - 1] == eol_char) {
                        break;
                    }
                    io_count_line(lineno);
                    io.buf[pos - 1] = b' ';
                    io.buf[pos] = b' ';
                    /* C searches again from bufpos; `pos` was the first match. */
                    eol = memchr(&io.buf[pos + 1..end], c).map(|next| pos + 1 + next);
                }
            }
            if let Some(eol) = eol {
                io.buf[eol] = 0;
                io.bufpos = eol + 1;
                io.bufsize -= io.bufpos - start;
                io.scanned = 0;
                io_count_line(lineno);
                return Some((start, eol));
            }
            io.scanned = io.bufsize;
        }

        if io_eof(io) {
            if io.bufsize > 0 {
                let start = io.bufpos;
                let end = start + io.bufsize;

                if end < io.buf.len() {
                    io.buf[end] = 0;
                }
                io.bufpos = end;
                io.bufsize = 0;
                io.scanned = 0;
                io_count_line(lineno);
                return Some((start, end));
            }
            return None;
        }

        if !can_read {
            return None;
        }

        if io.bufsize > 0 && io.bufpos > 0 {
            io.buf.copy_within(io.bufpos..io.bufpos + io.bufsize, 0);
        }

        if io.buf.len() == io.bufsize {
            /* C grows by BUFSIZ; grow geometrically so that huge records stay linear. */
            let bufalloc = if io.buf.is_empty() { BUFSIZ } else { io.buf.len() * 2 };
            io_grow_buf(io, bufalloc);
        }

        io.bufpos = 0;
        let room = io.buf.len() - io.bufsize;
        let readsize = unsafe {
            let dst = io.buf.as_mut_ptr().add(io.bufsize);
            io_read_raw(io, dst, room)
        };
        if io_error(io) != 0 {
            return None;
        }
        io.bufsize += readsize as usize;
        io.nread += readsize as usize;
        if io.nread >= IO_STREAM_SIZE && io.buf.len() < IO_BUFSIZE {
            /* This is a bulk stream, not one of the short answers (`git rev-parse`, the
             * list of refs, a directory listing ...) that most runs are. */
            io_grow_buf(io, IO_BUFSIZE);
        }
    }
}

/// C `io_get(io, &buf, c, can_read)`: the next `c`-terminated record, see the module docs.
/// `None` when no complete record is buffered and (`!can_read` or EOF/error).
#[inline]
pub fn io_get(io: &mut Io, c: u8, can_read: bool) -> Option<&mut [u8]> {
    let (start, end) = io_get_line(io, c, std::ptr::null_mut(), can_read, 0)?;

    Some(&mut io.buf[start..end])
}

pub fn io_write(io: &mut Io, buf: &[u8]) -> bool {
    let mut written = 0;

    while io_error(io) == 0 && written < buf.len() {
        let size = unsafe { libc::write(io.pipe, buf.as_ptr().add(written) as *const libc::c_void, buf.len() - written) };

        if size < 0 && (errno() == libc::EAGAIN || errno() == libc::EINTR) {
            continue;
        } else if size == -1 {
            io.error = errno();
        } else {
            written += size as usize;
        }
    }

    written == buf.len()
}

/// C `io_printf(io, fmt, ...)` with the text already formatted (see `io_printf!`).
/// Fails with `ENAMETOOLONG` when the text does not fit `SIZEOF_STR`, like C.
pub fn io_printf(io: &mut Io, msg: &[u8]) -> bool {
    /* FORMAT_BUFFER(buf, sizeof(buf), ...) */
    if msg.len() >= SIZEOF_STR {
        io.error = libc::ENAMETOOLONG;
        return false;
    }

    io_write(io, msg)
}

/// C `io_read_buf(io, buf, bufsize, allow_empty)`: read the first line, trimmed, into `buf`
/// (limited to `bufsize - 1` bytes), then `io_done`.  `buf` is left untouched when there is
/// no line.
pub fn io_read_buf<D: StrBuf + ?Sized>(io: &mut Io, buf: &mut D, bufsize: usize, allow_empty: bool) -> bool {
    let mut has_result = false;

    if let Some(result) = io_get(io, b'\n', true) {
        string_ncopy_do(buf, bufsize, string_trim(result));
        has_result = true;
    }

    io_done(io) && (has_result || allow_empty)
}

/// C `io_run_buf(argv, buf, bufsize, dir, allow_empty)`.
pub fn io_run_buf<S: AsRef<[u8]>, D: StrBuf + ?Sized>(argv: &[S], buf: &mut D, bufsize: usize, dir: Option<&[u8]>, allow_empty: bool) -> bool {
    let mut io = Io::new();

    io_run(&mut io, IO_RD, dir, &[], argv) && io_read_buf(&mut io, buf, bufsize, allow_empty)
}

/// C `io_load_file(io, separators, lineno, read_property, data)`.
fn io_load_file(io: &mut Io, separators: &[u8], lineno: *mut usize, read_property: IoReadFn<'_>) -> StatusCode {
    let mut state = SUCCESS;

    while state == SUCCESS {
        let (start, end) = match io_get_line(io, b'\n', lineno, true, b'\\') {
            Some(line) => line,
            None => break,
        };
        let name = string_trim(&io.buf[start..end]);
        let namelen = strcspn(name, separators);
        let value: &[u8] = if namelen < name.len() { string_trim(&name[namelen + 1..]) } else { b"" };

        state = read_property(&name[..namelen], value);
    }

    if state == SUCCESS && io_error(io) != 0 {
        state = error!("%s", io_strerror(io));
    }
    io_done(io);

    state
}

/// C `io_load_span(io, separators, &lineno, read_property, data)`: like [`io_load`], with
/// `lineno` counting the physical lines read so far.  (Both join backslash-newline
/// continuation lines, as in C.)
///
/// `*lineno` is up to date whenever `read_property` runs.  C callbacks read it through their
/// `data` pointer (`config->lineno` for the `file:line:` prefix of option errors); a Rust
/// closure cannot borrow it while it is lent to this function, so read it through a raw
/// pointer taken before the call (`let lineno_ptr: *mut usize = &mut lineno;` ...
/// `io_load_span(io, sep, unsafe { &mut *lineno_ptr }, &mut |name, value| { let lineno =
/// unsafe { lineno_ptr.read_volatile() }; ... })`).  The counter is written through
/// immediately (volatile), so such a read sees the current value.
pub fn io_load_span(io: &mut Io, separators: &[u8], lineno: &mut usize, read_property: IoReadFn<'_>) -> StatusCode {
    io_load_file(io, separators, lineno, read_property)
}

/// C `io_load(io, separators, read_property, data)`: `name<sep>value` lines.
pub fn io_load(io: &mut Io, separators: &[u8], read_property: IoReadFn<'_>) -> StatusCode {
    io_load_file(io, separators, std::ptr::null_mut(), read_property)
}

/// C `io_run_load(io, argv, separators, read_property, data)`.
pub fn io_run_load<S: AsRef<[u8]>>(io: &mut Io, argv: &[S], separators: &[u8], read_property: IoReadFn<'_>) -> StatusCode {
    if !io_run(io, IO_RD, None, &[], argv) {
        return error!("Failed to open IO");
    }
    io_load(io, separators, read_property)
}

/// C `io_memchr(buf, data, c)`: position just after the next `c` at or after offset `data`
/// in the line `buf`; `None` when `data` is out of range or `c` does not occur.
/// (C returns/accepts pointers; `data: Option<usize>` chains like the C NULL checks do.)
#[inline]
pub fn io_memchr(buf: &[u8], data: Option<usize>, c: u8) -> Option<usize> {
    let data = data?;
    if data >= buf.len() {
        return None;
    }
    crate::string::memchr(&buf[data..], c).map(|pos| data + pos + 1)
}

/// C `get_temp_dir()`: `$TMPDIR`, `$TEMP`, `$TMP` or `/tmp` (cached).
pub fn get_temp_dir() -> &'static [u8] {
    static TMP: Global<Option<&'static [u8]>> = Global::new(None);

    *TMP.get().get_or_insert_with(|| getenv("TMPDIR").or_else(|| getenv("TEMP")).or_else(|| getenv("TMP")).unwrap_or(b"/tmp"))
}

/// C `io_fprintf(file, fmt, ...)` with the text already formatted (see `io_fprintf!`):
/// true when everything was written.
pub fn io_fprintf(file: &mut dyn std::io::Write, msg: &[u8]) -> bool {
    file.write_all(msg).is_ok()
}
