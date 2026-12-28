// Copyright (c) 2026 qq88976321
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

//! What differs between the supported systems.  New code without a C counterpart.
//!
//! Linux with glibc is the reference; everything here does the same with what musl and macOS
//! have.  The rest of the program must not ask for the system it runs on, except for the
//! fast path of `io_can_read()`, which needs a Linux `timerfd`.

use std::os::raw::{c_char, c_int, c_void};

#[cfg(target_os = "macos")]
use libc::__error as errno_location;
#[cfg(target_os = "linux")]
use libc::__errno_location as errno_location;

/// C `errno`.
#[inline]
pub fn errno() -> c_int {
    unsafe { *errno_location() }
}

/// C `errno = error`.
#[inline]
pub fn set_errno(error: c_int) {
    unsafe { *errno_location() = error };
}

/// Runs `child_main(arg)` in a new process.  On Linux it borrows the memory of the parent, which
/// sleeps until the child has called `execve()` or `_exit()`, and runs on `stack`.
///
/// # Safety
///
/// `child_main` must not return, and must only make system calls. `stack` is the upper end of
/// enough unused memory, aligned to 16 bytes.
#[cfg(target_os = "linux")]
#[inline(always)]
pub unsafe fn create_child(child_main: extern "C" fn(*mut c_void) -> c_int, stack: *mut c_void, arg: *mut c_void) -> libc::pid_t {
    libc::clone(child_main, stack, libc::CLONE_VM | libc::CLONE_VFORK | libc::SIGCHLD, arg)
}

/// See above; here the child has a copy of the memory and of the stack of the parent.
///
/// # Safety
///
/// `child_main` must not return.
#[cfg(target_os = "macos")]
pub unsafe fn create_child(child_main: extern "C" fn(*mut c_void) -> c_int, _stack: *mut c_void, arg: *mut c_void) -> libc::pid_t {
    let pid = libc::fork();

    if pid == 0 {
        libc::_exit(child_main(arg));
    }
    pid
}

/// `execvpe()`, only for the child of [`create_child`].
///
/// # Safety
///
/// `argv` and `envp` are NULL-terminated vectors of C strings.
#[inline(always)]
pub unsafe fn exec_with_environment(file: *const c_char, argv: *const *const c_char, envp: *const *const c_char) {
    #[cfg(target_os = "linux")]
    libc::execvpe(file, argv, envp);

    #[cfg(target_os = "macos")]
    {
        /* The child has its own copy of `environ`. */
        *libc::_NSGetEnviron() = envp as *mut *mut c_char;
        libc::execvp(file, argv);
    }
}

/// `poll()` for data on `fd` for 500 us, or without a limit; for descriptors that `select()`
/// cannot take.
pub fn poll_readable(fd: c_int, can_block: bool) -> bool {
    let mut fds = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };

    #[cfg(target_os = "linux")]
    let ready = {
        let ts = libc::timespec { tv_sec: 0, tv_nsec: 500 * 1000 };

        unsafe { libc::ppoll(&mut fds, 1, if can_block { std::ptr::null() } else { &ts }, std::ptr::null()) }
    };
    /* No ppoll() there: a whole millisecond is the shortest time. */
    #[cfg(target_os = "macos")]
    let ready = unsafe { libc::poll(&mut fds, 1, if can_block { -1 } else { 1 }) };

    ready > 0
}

/// `fopen("/dev/tty", "r+")`.
#[cfg(target_os = "linux")]
#[inline]
pub fn open_terminal() -> *mut libc::FILE {
    unsafe { libc::fopen(c"/dev/tty".as_ptr(), c"r+".as_ptr()) }
}

/// `fopen("/dev/tty", "r+")`, which would never return if the terminal was closed just after tig
/// has been started.
#[cfg(target_os = "macos")]
pub fn open_terminal() -> *mut libc::FILE {
    unsafe {
        let fd = libc::open(c"/dev/tty".as_ptr(), libc::O_RDWR | libc::O_NONBLOCK);

        if fd < 0 {
            return std::ptr::null_mut();
        }
        libc::fcntl(fd, libc::F_SETFL, libc::fcntl(fd, libc::F_GETFL) & !libc::O_NONBLOCK);
        libc::fdopen(fd, c"r+".as_ptr())
    }
}

/// Whether a terminal that still accepts `tcgetattr()` has been closed.
#[cfg(target_os = "linux")]
#[inline]
pub fn is_terminal_at_end(_fd: c_int) -> bool {
    false
}

/// Whether a terminal that still accepts `tcgetattr()` has been closed, as macOS allows if that
/// happened before tig has opened it: there is something to read, but nothing in it.
#[cfg(target_os = "macos")]
pub fn is_terminal_at_end(fd: c_int) -> bool {
    unsafe {
        let mut fds: libc::fd_set = std::mem::zeroed();
        let mut timeout = libc::timeval { tv_sec: 0, tv_usec: 0 };
        let mut available: c_int = 0;

        libc::FD_ZERO(&mut fds);
        libc::FD_SET(fd, &mut fds);
        libc::select(fd + 1, &mut fds, std::ptr::null_mut(), std::ptr::null_mut(), &mut timeout) == 1
            && libc::ioctl(fd, libc::FIONREAD, &mut available) == 0
            && available == 0
    }
}

/// `regexec(regex, text, 0, NULL, 0) == 0` for a text that is not NUL terminated: the
/// range is passed through `REG_STARTEND` instead of `strlen()` (same matching, no copy).
#[cfg(not(target_env = "musl"))]
#[inline]
pub fn regex_matches(regex: &libc::regex_t, text: &[u8]) -> bool {
    let mut pmatch = libc::regmatch_t { rm_so: 0, rm_eo: text.len() as libc::regoff_t };

    unsafe { libc::regexec(regex, text.as_ptr() as *const c_char, 0, &mut pmatch, libc::REG_STARTEND) == 0 }
}

/// `regexec(regex, text, 0, NULL, 0) == 0` for a text that is not NUL terminated.  musl has no
/// `REG_STARTEND`, so the text is copied.
#[cfg(target_env = "musl")]
pub fn regex_matches(regex: &libc::regex_t, text: &[u8]) -> bool {
    static TERMINATED: crate::util::Global<Vec<u8>> = crate::util::Global::new(Vec::new());
    let terminated = TERMINATED.get();

    terminated.clear();
    terminated.extend_from_slice(text);
    terminated.push(0);
    unsafe { libc::regexec(regex, terminated.as_ptr() as *const c_char, 0, std::ptr::null_mut(), 0) == 0 }
}

/// What `wordexp()` makes of `~` or `~user`; an unknown user is left as it is.  Outside of glibc
/// `wordexp()` starts a shell or another program each time, at every start of tig.
#[cfg(not(target_env = "gnu"))]
pub fn expand_tilde(tilde: &[u8]) -> Vec<u8> {
    let user = &tilde[1..];

    if user.is_empty() {
        if let Some(home) = crate::string::getenv("HOME") {
            return home.to_vec();
        }
    }
    unsafe {
        let entry = if user.is_empty() { libc::getpwuid(libc::getuid()) } else { libc::getpwnam(crate::string::to_cstring(user).as_ptr()) };
        let home = if entry.is_null() { None } else { crate::string::from_cstr((*entry).pw_dir) };

        home.unwrap_or(tilde).to_vec()
    }
}

/// The path to start this program with once more.
pub fn own_executable() -> Option<Vec<u8>> {
    #[cfg(target_os = "linux")]
    return Some(b"/proc/self/exe".to_vec());

    #[cfg(target_os = "macos")]
    return std::env::current_exe().ok().map(|path| std::os::unix::ffi::OsStringExt::into_vec(path.into_os_string()));
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_env = "gnu"))]
    #[test]
    fn expand_tilde_of_users() {
        assert_eq!(super::expand_tilde(b"~"), std::env::var("HOME").unwrap().into_bytes());
        assert!(super::expand_tilde(b"~root").starts_with(b"/"));
        assert_eq!(super::expand_tilde(b"~no-such-user"), b"~no-such-user");
    }

    #[test]
    #[cfg_attr(miri, ignore = "calls regexec()")]
    fn regex_matches_only_within_the_text() {
        let mut regex: libc::regex_t = unsafe { std::mem::zeroed() };

        assert_eq!(unsafe { libc::regcomp(&mut regex, c"b$".as_ptr(), libc::REG_EXTENDED) }, 0);
        assert!(super::regex_matches(&regex, &b"abc"[..2]));
        assert!(!super::regex_matches(&regex, &b"abc"[..1]));
        unsafe { libc::regfree(&mut regex) };
    }
}
