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

//! The built-in reader of the `history-reader` option as a program of its own, for tests:
//!
//!     history-reader ARGUMENTS...
//!
//! prints what `git log ARGUMENTS...` prints, see `test/history-reader/SPEC.md`.

fn main() {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    std::process::exit(tig::history_reader::run(&arguments));
}
