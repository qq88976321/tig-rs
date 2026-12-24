//! Thin binary entry point; the program lives in the library (`tig::tig::main`).

use std::os::unix::ffi::OsStringExt;

fn main() {
    let argv: Vec<Vec<u8>> = std::env::args_os().map(|arg| arg.into_vec()).collect();
    let status = tig::tig::main(argv);
    std::process::exit(status);
}
