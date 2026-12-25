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
pub extern "C" fn main(argc: std::os::raw::c_int, argv: *const *const std::os::raw::c_char) -> std::os::raw::c_int {
    use std::ffi::CStr;

    let argv: Vec<Vec<u8>> = (0..argc.max(0) as isize)
        .map(|i| unsafe { CStr::from_ptr(*argv.offset(i)).to_bytes().to_vec() })
        .collect();
    let status = tig::tig::main(argv);
    std::process::exit(status);
}
