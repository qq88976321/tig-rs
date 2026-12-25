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

//! test/tools/test-graph.c — render the commit graph for `git log --pretty=raw --parents`
//! output read from stdin (used by the graph tests).
//!
//!     git log --pretty=raw --parents | test-graph [--ascii]

use tig::graph::{init_graph, Graph, GraphCanvas};
use tig::string::{cstr, prefixcmp, string_copy_rev};
use tig::types::GraphDisplay;

const USAGE: &str = "test-graph [--ascii]\n\
\n\
Example usage:\n\
	# git log --pretty=raw --parents | ./test-graph\n\
	# git log --pretty=raw --parents | ./test-graph --ascii";

/// `struct commit` of test-graph.c.
#[derive(Clone, Copy, Default)]
struct Commit {
    id: tig::string::Rev,
    canvas: GraphCanvas,
}

/// stdout with a `stdio`-like buffer (C: `printf`).
struct Output {
    buf: Vec<u8>,
}

impl Output {
    fn flush(&mut self) {
        let mut data = &self.buf[..];
        while !data.is_empty() {
            let n = unsafe { libc::write(libc::STDOUT_FILENO, data.as_ptr().cast(), data.len()) };
            if n <= 0 {
                if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            data = &data[n as usize..];
        }
        self.buf.clear();
    }
}

/// C `print_commit(graph, commit, title)` with `print_symbol()` inlined.
fn print_commit(out: &mut Output, graph: &Graph, commit: &Commit, title: &[u8], ascii: bool) {
    for (i, &symbol) in graph.symbols(&commit.canvas).iter().enumerate() {
        let chars = if ascii { graph.symbol_to_ascii(symbol) } else { graph.symbol_to_utf8(symbol) };

        out.buf.extend_from_slice(&chars[(i == 0) as usize..]);
    }
    out.buf.push(b' ');
    out.buf.extend_from_slice(cstr(title));
    out.buf.push(b'\n');
    if out.buf.len() >= 1 << 16 {
        out.flush();
    }
}

/// Read stdin into `buf[len..]`; returns the number of bytes read (0 at end of file).
fn read_stdin(buf: &mut Vec<u8>, len: usize) -> usize {
    loop {
        let n = unsafe { libc::read(libc::STDIN_FILENO, buf[len..].as_mut_ptr().cast(), buf.len() - len) };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return 0;
        }
        return n as usize;
    }
}

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let ascii = args.get(1).is_some_and(|arg| arg == "--ascii");

    if unsafe { libc::isatty(libc::STDIN_FILENO) } != 0 {
        tig::die!("%s", USAGE);
    }

    let Some(mut graph) = init_graph(GraphDisplay::V2) else {
        tig::die!("Failed to allocate graph");
    };

    let mut out = Output { buf: Vec::with_capacity(1 << 17) };
    let mut commits: Vec<Commit> = Vec::new();
    let mut pending = false;

    /* The read loop of test-graph.c main(): `commit ` lines start a commit (add_commit +
     * render_parents), the first indented line is its title.  C reads through `struct io`;
     * here: a plain line splitter over a growing buffer. */
    let mut buf = vec![0u8; 1 << 16];
    let mut start = 0;
    let mut end = 0;
    let mut eof = false;

    loop {
        let line: &[u8] = match buf[start..end].iter().position(|&c| c == b'\n') {
            Some(length) => {
                let line = start..start + length;
                start += length + 1;
                &buf[line]
            }
            None if !eof => {
                if start > 0 {
                    buf.copy_within(start..end, 0);
                    end -= start;
                    start = 0;
                }
                if end == buf.len() {
                    buf.resize(buf.len() * 2, 0);
                }
                let n = read_stdin(&mut buf, end);
                eof = n == 0;
                end += n;
                continue;
            }
            None if start < end => {
                let line = start..end;
                start = end;
                &buf[line]
            }
            None => break,
        };

        if prefixcmp(line, b"commit ") == 0 {
            let mut line = &line["commit ".len()..];
            let is_boundary = line.first() == Some(&b'-');

            if is_boundary {
                line = &line[1..];
            }

            let mut commit = Commit::default();
            string_copy_rev(&mut commit.id, line);
            graph.add_commit(&mut commit.canvas, &commit.id, line, is_boundary);
            graph.render_parents(&mut commit.canvas);
            commits.push(commit);
            pending = true;

            if let Some(nul) = line.iter().position(|&c| c == 0) {
                print_commit(&mut out, &graph, &commit, &line[nul + 1..], ascii);
                pending = false;
            }
        } else if prefixcmp(line, b"    ") == 0 {
            if !pending {
                continue;
            }

            print_commit(&mut out, &graph, commits.last().unwrap(), &line[4..], ascii);

            pending = false;
        }
    }

    out.flush();
}
