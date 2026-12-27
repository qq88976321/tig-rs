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

//! Lets the C compiler compare the constants and types of `src/curses.rs` with the headers of the
//! ncurses that the program is linked to.

use std::fmt::Write;
use std::io::Write as _;
use std::mem::{offset_of, size_of};
use std::process::{Command, Stdio};

use tig::curses::{attr_t, chtype, mmask_t, MEVENT, TERMTYPE};

/// `name` and value of the `pub const <name>: <type> = <number>;` in `source`, as C.
fn constants(source: &str) -> impl Iterator<Item = (&str, String)> {
    source.lines().filter_map(|line| {
        let (name, rest) = line.strip_prefix("pub const ")?.split_once(": ")?;
        let (_, value) = rest.strip_suffix(';')?.split_once(" = ")?;
        Some((name, value.replace("0o", "0")))
    })
}

#[test]
fn bindings_match_the_headers() {
    let mut program = String::from("#include <stddef.h>\n#include <curses.h>\n#include <term.h>\n");
    let mut check = |expression: &str, value: String| {
        writeln!(program, "_Static_assert((long long) ({expression}) == (long long) ({value}), \"{expression}\");").unwrap();
    };
    let mut constant_count = 0;

    for (name, value) in constants(include_str!("../src/curses.rs")) {
        check(name, value);
        constant_count += 1;
    }
    assert!(constant_count > 100, "only {constant_count} constants found");

    check("sizeof(chtype)", size_of::<chtype>().to_string());
    check("sizeof(attr_t)", size_of::<attr_t>().to_string());
    check("sizeof(mmask_t)", size_of::<mmask_t>().to_string());
    check("sizeof(MEVENT)", size_of::<MEVENT>().to_string());
    check("offsetof(MEVENT, y)", offset_of!(MEVENT, y).to_string());
    check("offsetof(MEVENT, bstate)", offset_of!(MEVENT, bstate).to_string());
    check("offsetof(TERMTYPE, Strings)", offset_of!(TERMTYPE, Strings).to_string());
    check("offsetof(TERMTYPE, num_Strings)", offset_of!(TERMTYPE, num_Strings).to_string());
    check("offsetof(TERMTYPE, ext_Strings)", offset_of!(TERMTYPE, ext_Strings).to_string());

    let mut compiler = Command::new("cc");
    if let Some(include) = option_env!("TIG_NCURSES_INCLUDE") {
        compiler.args(["-I", include, "-I", &format!("{include}/ncursesw")]);
    }
    let mut compiler = compiler
        .args(["-D_XOPEN_SOURCE_EXTENDED", "-D_GNU_SOURCE", "-fsyntax-only", "-x", "c", "-"])
        .stdin(Stdio::piped())
        .spawn()
        .expect("cc");
    compiler.stdin.take().unwrap().write_all(program.as_bytes()).unwrap();
    assert!(compiler.wait().unwrap().success());
}
