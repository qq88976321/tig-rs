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

//! argv.c / argv.h — argument arrays and `%(var)` formatting.
//!
//! # Argument array representation (one for the whole code base)
//!
//! C uses NULL-terminated `const char **`, where the array pointer itself may be `NULL`.
//!
//! * **Owned / growing arrays** (`const char **argv = NULL; argv_append(&argv, ...)`, option
//!   values such as `opt_file_args`, `view->argv`, `run_request.argv`): [`Argv`].  It derefs
//!   to `&[BString]` (index, iterate, `len()`), and keeps the C distinction between a `NULL`
//!   array ([`Argv::is_null`]) and an allocated empty one (after [`argv_free`]).
//! * **Read-only parameters** (`const char *argv[]`): `&[S] where S: AsRef<[u8]>`.  Both
//!   `&Argv`/`&[BString]` and static templates coerce to it.
//! * **Static templates** (`const char *argv[] = { "git", "log", arg, NULL }`): the
//!   [`argv!`] macro: `argv!["git", "log", arg, &owned]` is a `[&[u8]; N]` (elements:
//!   [`IntoArg`]).  No NULL terminator.  The `git.h` macros (`GIT_MAIN_LOG!` ...) expand to
//!   such arrays.
//! * `argv + n` pointer arithmetic becomes slicing: `&argv[n..]`.
//! * A nullable read-only array (`const char **files` that may be `NULL`) is
//!   `Option<&[BString]>`; [`Argv::as_option`] converts.
//!
//! Elements are byte strings without interior NULs (they end up in `execvp`).

use std::ops::{Deref, DerefMut};

use crate::options::{opt, opt_cmdline_args};
use crate::prompt::read_prompt;
use crate::prompt_history::HistoryKind;
use crate::repo::{repo, RepoObjectFormat};
use crate::string::{cstr, isspace, memchr, prefixcmp, string_ncopy, string_nformat, BString, Rev};
use crate::tig::{SIZEOF_MED_STR, SIZEOF_STR};
use crate::types::string_enum_compare;
use crate::util::Global;

pub const SIZEOF_ARG: usize = 32; /* Default argument array size. */
pub const DIFF_ARGS: &str = "%(diffargs)";

/// Owned, growable, nullable argument array (`const char **`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Argv {
    args: Option<Vec<BString>>,
}

impl Argv {
    /// The `NULL` array.
    pub const NULL: Argv = Argv { args: None };

    /// `const char **argv = NULL;`
    #[inline]
    pub const fn new() -> Argv {
        Argv { args: None }
    }

    /// Build from any list of byte-string-likes (result is non-NULL, even if empty).
    pub fn from_slice<S: AsRef<[u8]>>(src: &[S]) -> Argv {
        Argv { args: Some(src.iter().map(|arg| arg.as_ref().to_vec()).collect()) }
    }

    /// `argv == NULL`
    #[inline]
    pub fn is_null(&self) -> bool {
        self.args.is_none()
    }

    /// `Some(slice)` unless the array is `NULL` (for nullable `const char **` parameters).
    #[inline]
    pub fn as_option(&self) -> Option<&[BString]> {
        self.args.as_deref()
    }

    /// The underlying vector, allocating (non-NULL) if needed.  Use for in-place edits that C
    /// did through the pointer (`argv[i] = ""`, truncating, `push` without the "skip empty
    /// args" rule of [`argv_append`]).
    #[inline]
    pub fn vec(&mut self) -> &mut Vec<BString> {
        self.args.get_or_insert_with(Vec::new)
    }

    /// `free(argv); argv = NULL` (after `argv_free`), i.e. back to the `NULL` array.
    #[inline]
    pub fn set_null(&mut self) {
        self.args = None;
    }

    /// Move the array out, leaving `NULL` behind (`x = opt_cmdline_args; opt_cmdline_args = NULL`).
    #[inline]
    pub fn take(&mut self) -> Argv {
        Argv { args: self.args.take() }
    }
}

impl Deref for Argv {
    type Target = [BString];
    #[inline]
    fn deref(&self) -> &[BString] {
        match &self.args {
            Some(args) => args,
            None => &[],
        }
    }
}

impl DerefMut for Argv {
    #[inline]
    fn deref_mut(&mut self) -> &mut [BString] {
        match &mut self.args {
            Some(args) => args,
            None => &mut [],
        }
    }
}

/// Conversion of one [`argv!`] element to `&[u8]` (by value, so that the array can be bound
/// to a variable without borrowing temporaries).
pub trait IntoArg<'a> {
    fn into_arg(self) -> &'a [u8];
}

impl<'a> IntoArg<'a> for &'a [u8] {
    #[inline]
    fn into_arg(self) -> &'a [u8] {
        self
    }
}

impl<'a> IntoArg<'a> for &'a str {
    #[inline]
    fn into_arg(self) -> &'a [u8] {
        self.as_bytes()
    }
}

impl<'a> IntoArg<'a> for &'a Vec<u8> {
    #[inline]
    fn into_arg(self) -> &'a [u8] {
        self
    }
}

impl<'a> IntoArg<'a> for &'a String {
    #[inline]
    fn into_arg(self) -> &'a [u8] {
        self.as_bytes()
    }
}

impl<'a> IntoArg<'a> for &'a Rev {
    #[inline]
    fn into_arg(self) -> &'a [u8] {
        self.as_bytes()
    }
}

impl<'a, const N: usize> IntoArg<'a> for &'a [u8; N] {
    #[inline]
    fn into_arg(self) -> &'a [u8] {
        self
    }
}

impl<'a> IntoArg<'a> for &'a bstr::BStr {
    #[inline]
    fn into_arg(self) -> &'a [u8] {
        self
    }
}

/// C `concat_argv(argv, buf, buflen, sep, quoted)`.
///
/// Like C, every piece goes through `string_nformat()`: a piece that does not fit is cut off
/// *without* advancing the write position (the next piece overwrites it) and without an
/// error; `buf` is not touched at all when `argv` is empty.
fn concat_argv<S: AsRef<[u8]>>(argv: &[S], buf: &mut BString, buflen: usize, sep: &[u8], quoted: bool) -> bool {
    let mut bufpos = 0;
    let mut piece = BString::new();

    for (argc, arg) in argv.iter().enumerate() {
        let arg_sep: &[u8] = if argc > 0 { sep } else { b"" };
        let mut arg = cstr(arg.as_ref());

        if quoted && arg.iter().any(|&c| c == b' ' || c == b'\t' || c == b'"') {
            piece.clear();
            piece.extend_from_slice(cstr(arg_sep));
            piece.push(b'"');
            if !string_nformat(buf, buflen, Some(&mut bufpos), &piece) {
                return false;
            }

            while !arg.is_empty() {
                let pos = memchr(arg, b'"').unwrap_or(arg.len());
                let qesc: &[u8] = if pos < arg.len() { b"\\\"" } else { b"" };

                piece.clear();
                piece.extend_from_slice(&arg[..pos]);
                piece.extend_from_slice(qesc);
                if !string_nformat(buf, buflen, Some(&mut bufpos), &piece) {
                    return false;
                }
                if pos == arg.len() {
                    break;
                } else {
                    arg = &arg[pos + 1..];
                }
            }

            if !string_nformat(buf, buflen, Some(&mut bufpos), b"\"") {
                return false;
            }

            continue;
        }

        piece.clear();
        piece.extend_from_slice(cstr(arg_sep));
        piece.extend_from_slice(arg);
        if !string_nformat(buf, buflen, Some(&mut bufpos), &piece) {
            return false;
        }
    }

    true
}

/// C `argv_to_string(argv, buf, buflen, sep)`: join into `buf`, limited to what a `buflen`
/// byte C array holds.  NB (as in C): `buf` is left untouched when `argv` is empty, and an
/// argument that does not fit is cut off silently (see [`concat_argv`]).
pub fn argv_to_string<S: AsRef<[u8]>>(argv: &[S], buf: &mut BString, buflen: usize, sep: &[u8]) -> bool {
    concat_argv(argv, buf, buflen, sep, false)
}

/// C `argv_to_string_alloc(argv, sep)`.  NB: C sizes the buffer for the arguments only, so
/// with a non-empty separator the result is cut short (silently, like [`argv_to_string`]).
pub fn argv_to_string_alloc<S: AsRef<[u8]>>(argv: &[S], sep: &[u8]) -> Option<BString> {
    let size: usize = argv.iter().map(|arg| cstr(arg.as_ref()).len()).sum();
    let mut buf = BString::with_capacity(size);

    if argv_to_string(argv, &mut buf, size + 1, sep) {
        return Some(buf);
    }
    None
}

/// C `argv_to_string_quoted(argv, buf, buflen, sep)`.
pub fn argv_to_string_quoted<S: AsRef<[u8]>>(argv: &[S], buf: &mut BString, buflen: usize, sep: &[u8]) -> bool {
    concat_argv(argv, buf, buflen, sep, true)
}

/// C `parse_arg(&cmd, remove_quotes)`.  `buf` is the NUL-terminated command being split in
/// place, `*cmd` the offset of the unparsed rest.  Returns the argument as `(start, end)`
/// offsets into `buf`; `None` for an unterminated quote when removing quotes.
fn parse_arg(buf: &mut [u8], cmd: &mut usize, remove_quotes: bool) -> Option<(usize, usize)> {
    let mut quote = 0u8;
    let mut arg = *cmd;
    let mut next = arg;
    let mut pos = arg;

    while buf[pos] != 0 {
        let c = buf[pos];

        if c == b'"' || c == b'\'' {
            if quote == c {
                quote = 0;
                if remove_quotes {
                    if pos == arg {
                        arg += 1;
                        next += 1;
                    }
                    pos += 1;
                    continue;
                }
            } else if quote == 0 {
                quote = c;
                if remove_quotes {
                    if pos == arg {
                        arg += 1;
                        next += 1;
                    }
                    pos += 1;
                    continue;
                }
            }
        } else if quote != 0 && c == b'\\' {
            if remove_quotes {
                if pos == arg {
                    arg += 1;
                    next += 1;
                }
            } else {
                buf[next] = buf[pos];
                next += 1;
            }
            pos += 1;
            if buf[pos] == 0 {
                break;
            }
        }

        if quote == 0 && isspace(c) {
            break;
        }

        buf[next] = buf[pos];
        next += 1;
        pos += 1;
    }

    if buf[pos] != 0 {
        *cmd = pos + 1;
    } else {
        *cmd = pos;
    }
    buf[next] = 0;
    if !remove_quotes || quote == 0 {
        Some((arg, next))
    } else {
        None
    }
}

/// The argument splitting loop of C `split_argv_string()`.  `buf` is the NUL-terminated
/// command, split in place like in C; the arguments are returned as `(start, end)` offsets
/// into it.  `argc` is the number of arguments the caller already has (they count against
/// `SIZEOF_ARG`).  Returns the number of arguments found and whether the limit was kept.
pub fn split_argv_buffer(buf: &mut [u8], remove_quotes: bool, argc: usize, args: &mut [(u32, u32); SIZEOF_ARG]) -> (usize, bool) {
    /* Offset of the terminating NUL of the unparsed rest. */
    let mut end = buf.len() - 1;
    let mut cmd = 0;
    let mut count = 0;

    while buf[cmd] != 0 && argc + count < SIZEOF_ARG {
        let (arg, next) = match parse_arg(buf, &mut cmd, remove_quotes) {
            Some(arg) => arg,
            None => break,
        };

        args[count] = (arg as u32, next as u32);
        count += 1;

        /* cmd = string_trim(cmd); */
        while isspace(buf[cmd]) {
            cmd += 1;
        }
        if cmd < end {
            while end - 1 > cmd && isspace(buf[end - 1]) {
                end -= 1;
                buf[end] = 0;
            }
        }
    }

    (count, argc + count < SIZEOF_ARG)
}

/// C `split_argv_string(argv, &argc, cmd, remove_quotes)`.
fn split_argv_string(argv: &mut Argv, cmd: &[u8], remove_quotes: bool) -> bool {
    /* C splits the caller's buffer in place; work on a NUL-terminated copy. */
    let mut buf: Vec<u8> = Vec::with_capacity(cmd.len() + 1);
    buf.extend_from_slice(cstr(cmd));
    buf.push(0);
    let mut args = [(0u32, 0u32); SIZEOF_ARG];
    let argv = argv.vec();
    let (count, ok) = split_argv_buffer(&mut buf, remove_quotes, argv.len(), &mut args);

    argv.reserve(count);
    for &(arg, next) in &args[..count] {
        argv.push(buf[arg as usize..next as usize].to_vec());
    }

    ok
}

/// C `argv_from_string_no_quotes(argv, &argc, cmd)`: split `cmd` on blanks, honouring and
/// removing quotes, *appending* to `argv` (C `argc` is `argv.len()`; the array is non-NULL
/// afterwards).  Returns false when the `SIZEOF_ARG` limit is hit.  C splits `cmd` in place;
/// here the pieces are copied.
pub fn argv_from_string_no_quotes(argv: &mut Argv, cmd: &[u8]) -> bool {
    split_argv_string(argv, cmd, true)
}

/// C `argv_from_string(argv, &argc, cmd)`: like above but quotes are kept in the arguments.
pub fn argv_from_string(argv: &mut Argv, cmd: &[u8]) -> bool {
    split_argv_string(argv, cmd, false)
}

/// C `argv_free(argv)`: drop all elements.  A `NULL` array stays `NULL`, anything else becomes
/// an allocated empty array (C: `argv[0] = NULL`).
pub fn argv_free(argv: &mut Argv) {
    if let Some(args) = &mut argv.args {
        args.clear();
    }
}

/// C `argv_size(argv)`.
#[inline]
pub fn argv_size<S: AsRef<[u8]>>(argv: &[S]) -> usize {
    argv.len()
}

/// C `argv_append(&argv, arg)`.  NB: an empty `arg` is only stored as first element.
pub fn argv_append(argv: &mut Argv, arg: &[u8]) -> bool {
    argv_appendn(argv, arg, arg.len())
}

/// C `argv_appendn(&argv, arg, arglen)`.
pub fn argv_appendn(argv: &mut Argv, arg: &[u8], arglen: usize) -> bool {
    let argc = argv.len();
    if (arg.is_empty() || arg[0] == 0) && argc > 0 {
        return true;
    }
    let arg = crate::string::cstr(&arg[..arglen.min(arg.len())]);
    argv.vec().push(arg.to_vec());
    true
}

/// C `argv_append_array(&dst_argv, src_argv)`.
pub fn argv_append_array<S: AsRef<[u8]>>(dst_argv: &mut Argv, src_argv: &[S]) -> bool {
    for arg in src_argv {
        if !argv_append(dst_argv, arg.as_ref()) {
            return false;
        }
    }
    true
}

/// C `argv_copy(&dst, src)`.  (`src` must not alias `dst`; clone first if it does.)
pub fn argv_copy<S: AsRef<[u8]>>(dst: &mut Argv, src: &[S]) -> bool {
    argv_free(dst);
    for arg in src {
        if !argv_append(dst, arg.as_ref()) {
            return false;
        }
    }
    true
}

/// C `argv_contains(argv, arg)`.
pub fn argv_contains<S: AsRef<[u8]>>(argv: &[S], arg: &[u8]) -> bool {
    argv.iter().any(|a| a.as_ref() == arg)
}

/// C `argv_containsn(argv, arg, arglen)`: some element starts with `arg[..arglen]`.
pub fn argv_containsn<S: AsRef<[u8]>>(argv: &[S], arg: &[u8], arglen: usize) -> bool {
    argv.iter().any(|a| crate::string::strncmp(a.as_ref(), arg, arglen) == 0)
}

/// `argv_string` (`char[SIZEOF_STR]`).  Writers must keep the `SIZEOF_STR - 1` limit
/// (`string_ncopy(&mut env.x, SIZEOF_STR, ...)`).
pub type ArgvString = BString;
/// `argv_number`.
pub type ArgvNumber = u64;

/// `struct argv_env` (`ARGV_ENV_INFO`): the view variables behind `%(commit)` etc.
#[derive(Clone, Debug, Default)]
pub struct ArgvEnv {
    pub commit: ArgvString,
    pub blob: ArgvString,
    pub branch: ArgvString,
    pub directory: ArgvString,
    pub file: ArgvString,
    pub file_old: ArgvString,
    pub head: ArgvString,
    pub lineno: ArgvNumber,
    pub lineno_old: ArgvNumber,
    pub ref_: ArgvString,
    pub remote: ArgvString,
    pub stash: ArgvString,
    pub status: ArgvString,
    pub tag: ArgvString,
    pub text: ArgvString,
    pub refname: ArgvString,
    pub goto_lineno: u64,
    pub blame_lineno: u64,
    /// `char goto_id[SIZEOF_REV]`
    pub goto_id: Rev,
    /// `char search[SIZEOF_STR]`
    pub search: BString,
    /// `char none[1]`: always empty.
    pub none: BString,
    /// `--describe=<args>`: extra `git describe` arguments for the diff view's `Refs:`
    /// line, already split into words (empty: none given).
    pub describe: Vec<BString>,
}

/// `ARGV_ENV_INFO`: `(name, value if empty, initial value)` of the string/number variables,
/// in declaration order (numbers have `""`/`"0"`).
pub const ARGV_ENV_INFO: [(&str, &str, &str); 16] = [
    ("commit", "", "HEAD"),
    ("blob", "", ""),
    ("branch", "", ""),
    ("directory", ".", ""),
    ("file", "", ""),
    ("file_old", "", ""),
    ("head", "", "HEAD"),
    ("lineno", "", "0"),
    ("lineno_old", "", "0"),
    ("ref", "HEAD", ""),
    ("remote", "origin", ""),
    ("stash", "", ""),
    ("status", "", ""),
    ("tag", "", ""),
    ("text", "", ""),
    ("refname", "", ""),
];

static ARGV_ENV: Global<Option<ArgvEnv>> = Global::new(None);

/// `struct argv_env argv_env`: the one global instance (every view's `view->env`).
/// Initial values as in C: `commit = "HEAD"`, `head = "HEAD"`, everything else empty/0.
#[inline]
pub fn argv_env() -> &'static mut ArgvEnv {
    ARGV_ENV.get().get_or_insert_with(|| ArgvEnv {
        commit: b"HEAD".to_vec(),
        head: b"HEAD".to_vec(),
        ..ArgvEnv::default()
    })
}

/* enum argv_flag */
#[allow(non_upper_case_globals)]
pub const argv_flag_first: i32 = 1 << 0;
#[allow(non_upper_case_globals)]
pub const argv_flag_file_filter: i32 = 1 << 1;
#[allow(non_upper_case_globals)]
pub const argv_flag_rev_filter: i32 = 1 << 2;
/// Keep originally empty argv elements (e.g. bind ... '').
#[allow(non_upper_case_globals)]
pub const argv_flag_preserve_empty: i32 = 1 << 3;

/*
 * Argument formatting.
 */

/// `struct format_var`'s `value_ref`: which variable a `%(name)` refers to.  The value is
/// fetched when the variable is expanded (C reads through the pointer at that time).
#[derive(Clone, Copy, PartialEq, Eq)]
enum FormatValue {
    /// Index into `ARGV_ENV_INFO`.
    Env(usize),
    /// Index into `REPO_INFO`.
    Repo(usize),
}

/// `struct format_var`.
struct FormatVar {
    /// `"%(name)"`; `namelen` is its length.
    name: &'static str,
    value_ref: FormatValue,
    value_if_empty: &'static str,
}

macro_rules! format_var {
    ($index:expr, $name:literal, $ifempty:literal) => {
        FormatVar { name: concat!("%(", $name, ")"), value_ref: FormatValue::Env($index), value_if_empty: $ifempty }
    };
}

macro_rules! format_repo_var {
    ($index:expr, $name:literal) => {
        FormatVar { name: concat!("%(repo:", $name, ")"), value_ref: FormatValue::Repo($index), value_if_empty: "" }
    };
}

/// `struct format_var vars[]` of C `argv_format()`: `ARGV_ENV_INFO` then `REPO_INFO`.
static FORMAT_VARS: [FormatVar; 27] = [
    format_var!(0, "commit", ""),
    format_var!(1, "blob", ""),
    format_var!(2, "branch", ""),
    format_var!(3, "directory", "."),
    format_var!(4, "file", ""),
    format_var!(5, "file_old", ""),
    format_var!(6, "head", ""),
    format_var!(7, "lineno", ""),
    format_var!(8, "lineno_old", ""),
    format_var!(9, "ref", "HEAD"),
    format_var!(10, "remote", "origin"),
    format_var!(11, "stash", ""),
    format_var!(12, "status", ""),
    format_var!(13, "tag", ""),
    format_var!(14, "text", ""),
    format_var!(15, "refname", ""),
    format_repo_var!(10, "object_format"),
    format_repo_var!(0, "head"),
    format_repo_var!(1, "head_id"),
    format_repo_var!(2, "remote"),
    format_repo_var!(3, "upstream"),
    format_repo_var!(4, "cdup"),
    format_repo_var!(5, "prefix"),
    format_repo_var!(6, "git_dir"),
    format_repo_var!(7, "worktree"),
    format_repo_var!(8, "exec_dir"),
    format_repo_var!(9, "is_inside_work_tree"),
];

/// Index of `file` in `ARGV_ENV_INFO` (C: `vars[i].value_ref == &argv_env.file`).
const FORMAT_VAR_FILE: FormatValue = FormatValue::Env(4);

/// `struct format_context`.
struct FormatContext {
    /// C `struct argv_env *` behind the `value_ref` pointers.  Raw, because the variables
    /// are read one at a time between calls (`read_prompt()`) that may reach the same env.
    argv_env: *mut ArgvEnv,
    /// `char buf[SIZEOF_MED_STR]`
    buf: BString,
    bufpos: usize,
    argv_flags: i32,
}

/// The typed value behind a `value_ref`, i.e. what the C formatter would read.
enum FormatArg<'a> {
    String(&'a [u8]),
    Number(u64),
    Bool(bool),
}

fn format_var_value(argv_env: &ArgvEnv, value_ref: FormatValue) -> FormatArg<'_> {
    match value_ref {
        FormatValue::Env(index) => match index {
            0 => FormatArg::String(&argv_env.commit),
            1 => FormatArg::String(&argv_env.blob),
            2 => FormatArg::String(&argv_env.branch),
            3 => FormatArg::String(&argv_env.directory),
            4 => FormatArg::String(&argv_env.file),
            5 => FormatArg::String(&argv_env.file_old),
            6 => FormatArg::String(&argv_env.head),
            7 => FormatArg::Number(argv_env.lineno),
            8 => FormatArg::Number(argv_env.lineno_old),
            9 => FormatArg::String(&argv_env.ref_),
            10 => FormatArg::String(&argv_env.remote),
            11 => FormatArg::String(&argv_env.stash),
            12 => FormatArg::String(&argv_env.status),
            13 => FormatArg::String(&argv_env.tag),
            14 => FormatArg::String(&argv_env.text),
            _ => FormatArg::String(&argv_env.refname),
        },
        FormatValue::Repo(index) => {
            let repo = repo();

            match index {
                0 => FormatArg::String(&repo.head),
                1 => FormatArg::String(repo.head_id.as_bytes()),
                2 => FormatArg::String(&repo.remote),
                3 => FormatArg::String(&repo.upstream),
                4 => FormatArg::String(&repo.cdup),
                5 => FormatArg::String(&repo.prefix),
                6 => FormatArg::String(&repo.git_dir),
                7 => FormatArg::String(&repo.worktree),
                8 => FormatArg::String(&repo.exec_dir),
                /* repo_object_format_formatter() */
                10 => FormatArg::String(if repo.object_format == RepoObjectFormat::Sha256 { b"sha256" } else { b"sha1" }),
                _ => FormatArg::Bool(repo.is_inside_work_tree),
            }
        }
    }
}

/// C `string_format_from(format->buf, &format->bufpos, "%s", value)`.
#[inline]
fn format_buf_append(format: &mut FormatContext, value: &[u8]) -> bool {
    string_nformat(&mut format.buf, SIZEOF_MED_STR, Some(&mut format.bufpos), cstr(value))
}

/// C `argv_string_formatter()`, also behind `repo_str_formatter()`, `repo_ref_formatter()`
/// and `repo_rev_formatter()`.
fn argv_string_formatter(format: &mut FormatContext, var: &FormatVar, value: &[u8]) -> bool {
    let mut value = cstr(value);

    if value.is_empty() {
        value = var.value_if_empty.as_bytes();
    }

    if value.is_empty() {
        return true;
    }

    format_buf_append(format, value)
}

/// C `argv_number_formatter()`.
fn argv_number_formatter(format: &mut FormatContext, value: u64) -> bool {
    let mut digits = [0u8; 20];
    let mut pos = digits.len();
    let mut value = value;

    /* "%lu" */
    loop {
        pos -= 1;
        digits[pos] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }

    format_buf_append(format, &digits[pos..])
}

/// C `bool_formatter()`.
fn bool_formatter(format: &mut FormatContext, value: bool) -> bool {
    format_buf_append(format, if value { b"true" } else { b"false" })
}

/// C `vars[i].formatter(format, &vars[i])`.
fn format_var_expand(format: &mut FormatContext, var: &FormatVar) -> bool {
    /* The value lives in the env/repo globals, not in `format.buf`. */
    let argv_env: &ArgvEnv = unsafe { &*format.argv_env };

    match format_var_value(argv_env, var.value_ref) {
        FormatArg::String(value) => argv_string_formatter(format, var, value),
        FormatArg::Number(value) => argv_number_formatter(format, value),
        FormatArg::Bool(value) => bool_formatter(format, value),
    }
}

/// C `format_expand_arg(format, name, end)`: `name` starts at the `%(` of the variable and
/// runs to the end of the argument, `end` is the offset in `name` just after the `)`.
#[inline(never)]
fn format_expand_arg(format: &mut FormatContext, name: &[u8], end: usize) -> bool {
    if prefixcmp(name, b"%(prompt") == 0 {
        let mut prompt: &[u8] = b"Command argument: ";
        let mut msgbuf = BString::new();
        let msgstart = "%(prompt".len();
        let msglen = end as isize - msgstart as isize - 1;

        if msglen > 0 {
            string_ncopy(&mut msgbuf, SIZEOF_STR, &name[msgstart..msgstart + msglen as usize]);
            let mut msg = &msgbuf[..];

            while let [c, rest @ ..] = msg {
                if !isspace(*c) {
                    break;
                }
                msg = rest;
            }
            if !msg.is_empty() {
                prompt = msg;
            }
        }

        let value = match read_prompt(prompt, HistoryKind::Argument) {
            Some(value) => value,
            None => return false,
        };
        return format_buf_append(format, &value);
    }

    for var in FORMAT_VARS.iter() {
        if string_enum_compare(name, var.name.as_bytes(), var.name.len()) != 0 {
            continue;
        }

        if var.value_ref == FORMAT_VAR_FILE && (format.argv_flags & argv_flag_file_filter) == 0 {
            return true;
        }

        return format_var_expand(format, var);
    }

    false
}

/// C `format_append_arg(format, &dst_argv, arg)`.
fn format_append_arg(format: &mut FormatContext, dst_argv: &mut Argv, arg: &[u8]) -> bool {
    let arg = cstr(arg);
    /* Only for run-request formatting (argv_flag_preserve_empty): keep
     * originally empty argv elements from bind ... ''. Internal command
     * templates still use "" as omittable placeholders via argv_appendn. */
    let preserve_empty = arg.is_empty() && (format.argv_flags & argv_flag_preserve_empty) != 0;

    format.buf.clear();
    format.bufpos = 0;

    let mut arg = Some(arg);
    while let Some(text) = arg {
        let var = bstr::ByteSlice::find(text, "%(");
        let esc = bstr::ByteSlice::find(text, "%%");
        let is_escaped = match (esc, var) {
            (Some(esc), Some(var)) => esc < var,
            (Some(_), None) => true,
            (None, _) => false,
        };
        let var = if is_escaped { None } else { var };
        let closing = var.and_then(|var| memchr(&text[var..], b')').map(|pos| var + pos));
        let next = if is_escaped { esc.map(|esc| esc + 2) } else { closing.map(|closing| closing + 1) };
        let len = match (var, esc) {
            (Some(var), _) => var,
            (None, Some(esc)) if is_escaped => esc + 1,
            _ => text.len(),
        };

        if var.is_some() && closing.is_none() {
            return false;
        }

        if len > 0 && !string_nformat(&mut format.buf, SIZEOF_MED_STR, Some(&mut format.bufpos), &text[..len]) {
            return false;
        }

        if let (Some(var), Some(next)) = (var, next) {
            if !format_expand_arg(format, &text[var..], next - var) {
                return false;
            }
        }

        arg = next.map(|next| &text[next..]);
    }

    let buf = cstr(&format.buf);
    if buf.is_empty() && preserve_empty {
        dst_argv.vec().push(BString::new());
        return true;
    }

    argv_append(dst_argv, buf)
}

/// C `format_append_argv(format, &dst_argv, src_argv)`.  `src_argv` is one of the option
/// arrays; like the C pointer it is read while it is being expanded.
fn format_append_argv(format: &mut FormatContext, dst_argv: &mut Argv, src_argv: &'static Argv) -> bool {
    if src_argv.is_null() {
        return argv_append(dst_argv, b"");
    }

    let mut argc = 0;
    while argc < src_argv.len() {
        if !format_append_arg(format, dst_argv, &src_argv[argc]) {
            return false;
        }
        argc += 1;
    }

    true
}

/// C `argv_format(argv_env, &dst_argv, src_argv, flags)`: expand `%(...)` variables of
/// `src_argv` into `dst_argv` (which is freed first).  `flags` are `argv_flag_*` bits.
/// May prompt the user (`%(prompt ...)`).
pub fn argv_format<S: AsRef<[u8]>>(argv_env: &mut ArgvEnv, dst_argv: &mut Argv, src_argv: &[S], flags: i32) -> bool {
    let mut format = FormatContext { argv_env, buf: BString::new(), bufpos: 0, argv_flags: flags };
    let mut argc = 0;

    argv_free(dst_argv);

    while argc < src_argv.len() {
        let arg = cstr(src_argv[argc].as_ref());

        if arg == b"%(fileargs)" {
            if (flags & argv_flag_file_filter) != 0
                && !(if !opt().file_args.is_null() { argv_append_array(dst_argv, &opt().file_args) } else { argv_append(dst_argv, b"") })
            {
                break;
            }
        } else if arg == DIFF_ARGS.as_bytes() {
            if !format_append_argv(&mut format, dst_argv, &opt().diff_options) {
                break;
            }
        } else if arg == b"%(blameargs)" {
            if !format_append_argv(&mut format, dst_argv, &opt().blame_options) {
                break;
            }
        } else if arg == b"%(logargs)" {
            if !format_append_argv(&mut format, dst_argv, &opt().log_options) {
                break;
            }
        } else if arg == b"%(mainargs)" {
            if !format_append_argv(&mut format, dst_argv, &opt().main_options) {
                break;
            }
        } else if arg == b"%(cmdlineargs)" {
            if !format_append_argv(&mut format, dst_argv, opt_cmdline_args()) {
                break;
            }
        } else if arg == b"%(revargs)" || ((flags & argv_flag_first) != 0 && arg == b"%(commit)") {
            if (flags & argv_flag_rev_filter) != 0 {
                if opt().rev_args.is_null() && !argv_append(dst_argv, b"") {
                    return false;
                }
                // PR #1479: --follow needs a path; drop it while the file filter is off.
                for rev_arg in opt().rev_args.iter() {
                    if (flags & argv_flag_file_filter) == 0 && rev_arg.as_slice() == b"--follow" {
                        continue;
                    }
                    if !argv_append(dst_argv, rev_arg) {
                        return false;
                    }
                }
            }
        } else if !format_append_arg(&mut format, dst_argv, arg) {
            break;
        }
        argc += 1;
    }

    argc == src_argv.len()
}

/// C `argv_find_rev_flag(argv, argc, arg, arglen, &search_offset, &with_graph, &with_reflog)`.
#[inline]
fn argv_find_rev_flag(
    argv: &[&str],
    arg: &[u8],
    search_offset: Option<&mut usize>,
    with_graph: Option<&mut bool>,
    with_reflog: Option<&mut bool>,
) -> bool {
    let arglen = arg.len();

    for flag in argv {
        let flag = flag.as_bytes();
        let flaglen = flag.len();

        if flaglen > arglen || &arg[..flaglen] != flag {
            continue;
        }

        if let Some(search_offset) = search_offset {
            *search_offset = flaglen;
        } else if flaglen != arglen && flag[flaglen - 1] != b'=' {
            continue;
        }

        if let Some(with_graph) = with_graph {
            *with_graph = false;
        }
        if let Some(with_reflog) = with_reflog {
            *with_reflog = true;
        }

        return true;
    }

    false
}

/// `struct rev_flags`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RevFlags {
    pub search_offset: usize,
    pub with_graph: bool,
    pub with_reflog: bool,
}

/// C `argv_parse_rev_flag(arg, &flags)`; `flags` may be `None` (C passes NULL to only test).
pub fn argv_parse_rev_flag(arg: &[u8], rev_flags: Option<&mut RevFlags>) -> bool {
    static WITH_GRAPH: [&str; 56] = [
        "--after=",
        "--all",
        "--all-match",
        "--ancestry-path",
        "--author-date-order",
        "--basic-regexp",
        "--before=",
        "--boundary",
        "--branches",
        "--branches=",
        "--cherry",
        "--cherry-mark",
        "--cherry-pick",
        "--committer=",
        "--date-order",
        "--dense",
        "--exclude=",
        "--extended-regexp",
        "--first-parent",
        "--fixed-strings",
        "--full-history",
        "--graph",
        "--glob=",
        "--left-only",
        "--max-parents=",
        "--max-age=",
        "--merge",
        "--merges",
        "--min-parents=",
        "--no-max-parents",
        "--no-min-parents",
        "--no-walk",
        "--not",
        "--perl-regexp",
        "--pickaxe-all",
        "--pickaxe-regex",
        "--reflog",
        "--regexp-ignore-case",
        "--remotes",
        "--remotes=",
        "--remove-empty",
        "--reverse",
        "--right-only",
        "--simplify-by-decoration",
        "--simplify-merges",
        "--since=",
        "--skip=",
        "--sparse",
        "--stdin",
        "--tags",
        "--tags=",
        "--topo-order",
        "--until=",
        "-E",
        "-F",
        "-i",
    ];
    static NO_GRAPH: [&str; 3] = ["--no-merges", "--follow", "--author="];
    static WITH_REFLOG: [&str; 2] = ["--walk-reflogs", "-g"];
    static SEARCH_NO_GRAPH: [&str; 5] = ["--grep-reflog=", "--grep=", "-G", "-S", "-L"];
    let arg = cstr(arg);
    let arglen = arg.len();
    let mut graph = true;
    let mut reflog = false;
    let mut search = 0;

    if argv_find_rev_flag(&WITH_GRAPH, arg, None, None, None)
        || argv_find_rev_flag(&NO_GRAPH, arg, None, Some(&mut graph), None)
        || argv_find_rev_flag(&WITH_REFLOG, arg, None, None, Some(&mut reflog))
        || argv_find_rev_flag(&SEARCH_NO_GRAPH, arg, Some(&mut search), Some(&mut graph), None)
    {
        if let Some(rev_flags) = rev_flags {
            rev_flags.search_offset = if search != 0 { search } else { arglen };
            rev_flags.with_graph = graph;
            rev_flags.with_reflog = reflog;
        }
        return true;
    }

    false
}

/// C `argv_format_arg(argv_env, src_arg)`: expand a single argument; `None` on failure.
pub fn argv_format_arg(argv_env: &mut ArgvEnv, src_arg: &[u8]) -> Option<BString> {
    let src_argv = [src_arg];
    let mut dst_argv = Argv::new();

    if argv_format(argv_env, &mut dst_argv, &src_argv, argv_flag_file_filter | argv_flag_rev_filter) {
        /* C returns dst_argv[0]. */
        return dst_argv.take().args.and_then(|args| args.into_iter().next());
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_basics() {
        let mut argv = Argv::new();
        assert!(argv.is_null() && argv.is_empty() && argv.as_option().is_none());
        argv_free(&mut argv);
        assert!(argv.is_null());

        /* An empty argument is only stored as the first element. */
        assert!(argv_append(&mut argv, b""));
        assert!(argv_append(&mut argv, b""));
        assert!(argv_append(&mut argv, b"log"));
        assert!(argv_appendn(&mut argv, b"--stat=80", 6));
        assert_eq!(&argv[..], &[b"".to_vec(), b"log".to_vec(), b"--stat".to_vec()]);
        assert_eq!(argv_size(&argv), 3);
        assert!(argv_contains(&argv, b"log"));
        assert!(!argv_contains(&argv, b"lo"));
        assert!(argv_containsn(&argv, b"--stat=1", 6));
        assert!(!argv_containsn(&argv, b"--stat=1", 7));

        let owned = b"HEAD".to_vec();
        let rev = {
            let mut rev = Rev::new();
            crate::string::string_copy_rev(&mut rev, b"0123456789abcdef0123456789abcdef01234567");
            rev
        };
        let template = argv!["git", "show", &owned, &rev, b"--", &owned[..2]];
        assert_eq!(template.len(), 6);
        assert_eq!(template[2], b"HEAD");
        assert_eq!(template[3].len(), 40);
        assert_eq!(template[5], b"HE");

        let mut copy = Argv::new();
        assert!(argv_copy(&mut copy, &template));
        assert_eq!(copy.len(), 6);
        assert!(argv_append_array(&mut copy, &argv[1..]));
        assert_eq!(copy.len(), 8);
        assert_eq!(copy[7], b"--stat");
        assert_eq!(Argv::from_slice(&template)[..6], copy[..6]);

        argv_free(&mut copy);
        assert!(!copy.is_null() && copy.is_empty());
        assert_eq!(copy.as_option(), Some(&[][..]));
        let moved = argv.take();
        assert!(argv.is_null() && moved.len() == 3);

        let env = argv_env();
        assert_eq!(env.commit, b"HEAD");
        assert_eq!(env.head, b"HEAD");
    }
}
