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

//! Thin binary entry point; the program lives in the library (`tig::tig::main`).
//!
//! This is a plain C `main` (`#![no_main]`) instead of a Rust `fn main()`: std's runtime
//! start-up (`lang_start`) is observable from the outside and tig.c has none of it.  It
//! sets `SIGPIPE` to `SIG_IGN` before `parse_options()` runs (C tig only ignores it after
//! option parsing, so `tig -h | true` is killed by `SIGPIPE` and exits with 141, and an
//! inherited disposition is kept), re-opens closed standard descriptors on `/dev/null`,
//! and installs a `SIGSEGV`/`SIGBUS` handler on an alternate signal stack.  Skipping it
//! also saves a dozen system calls per start.

#![cfg_attr(not(test), no_main)]

/* `cargo test` builds this file with the libtest harness, which brings its own `main`. */
#[cfg(not(test))]
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn main(argc: std::os::raw::c_int, argv: *const *const std::os::raw::c_char) -> std::os::raw::c_int {
    use std::ffi::{CStr, OsString};
    use std::os::unix::ffi::OsStringExt;

    let argv: Vec<Vec<u8>> = (0..argc.max(0) as isize)
        .map(|i| unsafe { CStr::from_ptr(*argv.offset(i)).to_bytes().to_vec() })
        .collect();
    if argv.get(1).is_some_and(|argument| argument == tig::history_reader::READER_ARGUMENT.as_bytes()) {
        let arguments: Vec<OsString> = argv.into_iter().skip(2).map(OsString::from_vec).collect();
        std::process::exit(tig::history_reader::run_or_git(&arguments));
    }

    /* glibc malloc: serve blocks of 32 kB and more with mmap() (default: 128 kB).  The line
     * and row arrays of a view grow by doubling; below the threshold every step leaves the
     * old block behind as a hole in the heap (a few thousand lines: ~150 kB of holes),
     * above it the block is grown in place with mremap() and given back when freed. */
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 32 * 1024);
    }

    let status = tig::tig::main(argv);
    std::process::exit(status);
}

/// The unwinder interface of `libgcc_s.so.1`, stubbed out.
///
/// The program is built with `panic = "abort"`, so no frame is ever unwound, but the
/// precompiled std still references the `_Unwind_*` functions (landing pads that are never
/// reached, the personality routine, the panic backtrace printer).  Linking the real ones
/// makes the dynamic loader map and relocate `libgcc_s.so.1` at every start: about 100 kB
/// of resident memory, an `openat`/`mmap` round and symbol lookups that the C tig does not
/// have.  With these definitions in the executable the linker (`--as-needed`) drops the
/// library.  The only observable difference is in a *Rust panic* message (a bug by
/// definition): `RUST_BACKTRACE=1` prints no stack frames.
#[cfg(all(not(test), target_os = "linux"))]
mod unwind_stubs {
    use std::os::raw::{c_int, c_void};

    const URC_END_OF_STACK: c_int = 5;

    #[no_mangle]
    pub extern "C" fn _Unwind_Backtrace(_trace: *const c_void, _arg: *mut c_void) -> c_int {
        URC_END_OF_STACK
    }

    #[no_mangle]
    pub extern "C" fn _Unwind_Resume(_exception: *mut c_void) -> ! {
        std::process::abort()
    }

    #[no_mangle]
    pub extern "C" fn _Unwind_GetIP(_context: *mut c_void) -> usize {
        0
    }

    #[no_mangle]
    pub extern "C" fn _Unwind_GetIPInfo(_context: *mut c_void, ip_before_insn: *mut c_int) -> usize {
        if !ip_before_insn.is_null() {
            unsafe { *ip_before_insn = 0 };
        }
        0
    }

    #[no_mangle]
    pub extern "C" fn _Unwind_GetLanguageSpecificData(_context: *mut c_void) -> *mut c_void {
        std::ptr::null_mut()
    }

    #[no_mangle]
    pub extern "C" fn _Unwind_GetRegionStart(_context: *mut c_void) -> usize {
        0
    }

    #[no_mangle]
    pub extern "C" fn _Unwind_GetTextRelBase(_context: *mut c_void) -> usize {
        0
    }

    #[no_mangle]
    pub extern "C" fn _Unwind_GetDataRelBase(_context: *mut c_void) -> usize {
        0
    }

    #[no_mangle]
    pub extern "C" fn _Unwind_SetGR(_context: *mut c_void, _index: c_int, _value: usize) {}

    #[no_mangle]
    pub extern "C" fn _Unwind_SetIP(_context: *mut c_void, _value: usize) {}
}
