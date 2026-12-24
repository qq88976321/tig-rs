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

use crate::string::{BString, Rev};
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

/// C `argv_to_string(argv, buf, buflen, sep)`: join into `buf` (overwritten), limited to what
/// a `buflen` byte C array holds.
pub fn argv_to_string<S: AsRef<[u8]>>(argv: &[S], buf: &mut BString, buflen: usize, sep: &[u8]) -> bool {
    todo!("argv_to_string")
}

/// C `argv_to_string_alloc(argv, sep)`.  NB: C sizes the buffer for the arguments only, so
/// this returns `None` whenever a non-empty separator makes the result longer than that.
pub fn argv_to_string_alloc<S: AsRef<[u8]>>(argv: &[S], sep: &[u8]) -> Option<BString> {
    todo!("argv_to_string_alloc")
}

/// C `argv_to_string_quoted(argv, buf, buflen, sep)`.
pub fn argv_to_string_quoted<S: AsRef<[u8]>>(argv: &[S], buf: &mut BString, buflen: usize, sep: &[u8]) -> bool {
    todo!("argv_to_string_quoted")
}

/// C `argv_from_string_no_quotes(argv, &argc, cmd)`: split `cmd` on blanks, honouring and
/// removing quotes, *appending* to `argv` (C `argc` is `argv.len()`).  Returns false when the
/// `SIZEOF_ARG` limit is hit.  C splits `cmd` in place; here the pieces are copied.
pub fn argv_from_string_no_quotes(argv: &mut Argv, cmd: &[u8]) -> bool {
    todo!("argv_from_string_no_quotes")
}

/// C `argv_from_string(argv, &argc, cmd)`: like above but quotes are kept in the arguments.
pub fn argv_from_string(argv: &mut Argv, cmd: &[u8]) -> bool {
    todo!("argv_from_string")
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

/// C `argv_format(argv_env, &dst_argv, src_argv, flags)`: expand `%(...)` variables of
/// `src_argv` into `dst_argv` (which is freed first).  `flags` are `argv_flag_*` bits.
/// May prompt the user (`%(prompt ...)`).
pub fn argv_format<S: AsRef<[u8]>>(argv_env: &mut ArgvEnv, dst_argv: &mut Argv, src_argv: &[S], flags: i32) -> bool {
    todo!("argv_format")
}

/// C `argv_format_arg(argv_env, src_arg)`: expand a single argument; `None` on failure.
pub fn argv_format_arg(argv_env: &mut ArgvEnv, src_arg: &[u8]) -> Option<BString> {
    todo!("argv_format_arg")
}

/// `struct rev_flags`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RevFlags {
    pub search_offset: usize,
    pub with_graph: bool,
    pub with_reflog: bool,
}

/// C `argv_parse_rev_flag(arg, &flags)`; `flags` may be `None` (C passes NULL to only test).
pub fn argv_parse_rev_flag(arg: &[u8], flags: Option<&mut RevFlags>) -> bool {
    todo!("argv_parse_rev_flag")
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
