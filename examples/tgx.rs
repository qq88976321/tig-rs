//! Extended test-graph, the differential test driver of the graph renderers:
//!
//!     git log --pretty=raw --parents | tgx v1|v2 ascii|utf8|chtype|colors
//!
//! Prints, per commit, the symbols in the given form, `graph.is_merge()` and the title.
//! `tools/tgx.c` is the same program for the C implementation; the outputs must be
//! byte-identical (`tools/graph-difftest`).

use std::io::{BufRead, Write};

use tig::graph::{init_graph, Graph, GraphCanvas};
use tig::string::{cstr, string_copy_rev, Rev};
use tig::types::GraphDisplay;

extern "C" {
    static mut acs_map: [u32; 128];
}

fn print_commit(out: &mut Vec<u8>, graph: &Graph, canvas: &GraphCanvas, title: &[u8], mode: usize) {
    graph.foreach_symbol(canvas, &mut |graph, symbol, color_id, first| {
        match mode {
            0 => out.extend_from_slice(&graph.symbol_to_ascii(symbol)[first as usize..]),
            1 => out.extend_from_slice(&graph.symbol_to_utf8(symbol)[first as usize..]),
            2 => {
                let c = graph.symbol_to_chtype(symbol);
                if !first {
                    write!(out, "{:x},", c[0]).unwrap();
                }
                write!(out, "{:x} ", c[1]).unwrap();
            }
            _ => out.push(if color_id < 0 { b'*' } else { b'a' + color_id as u8 }),
        }
        false
    });
    if canvas.size != 0 {
        write!(out, " {}", graph.is_merge(canvas) as i32).unwrap();
    }
    out.push(b' ');
    out.extend_from_slice(cstr(title));
    out.push(b'\n');
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        tig::die!("usage");
    }
    let display = if args[1] == "v1" {
        GraphDisplay::V1
    } else if args[1] == "v2h" {
        GraphDisplay::V2_HORIZONTAL_CROSSOVER
    } else {
        GraphDisplay::V2
    };
    let mut graph = init_graph(display).unwrap();
    let mode = match args[2].as_str() {
        "ascii" => 0,
        "utf8" => 1,
        "chtype" => 2,
        _ => 3,
    };
    for i in 0..128 {
        unsafe { (*std::ptr::addr_of_mut!(acs_map))[i] = i as u32 | tig::curses::A_ALTCHARSET };
    }

    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    let mut out = Vec::new();
    let mut buf = Vec::new();
    let mut pending: Option<GraphCanvas> = None;

    loop {
        buf.clear();
        if input.read_until(b'\n', &mut buf).unwrap() == 0 {
            break;
        }
        if buf.last() == Some(&b'\n') {
            buf.pop();
        }
        let line = &buf[..];

        if line.starts_with(b"commit ") {
            let mut line = &line[7..];
            let is_boundary = line.first() == Some(&b'-');
            if is_boundary {
                line = &line[1..];
            }
            let mut id = Rev::new();
            let mut canvas = GraphCanvas::default();
            string_copy_rev(&mut id, line);
            graph.add_commit(&mut canvas, &id, line, is_boundary);
            graph.render_parents(&mut canvas);
            pending = Some(canvas);
            if let Some(nul) = line.iter().position(|&c| c == 0) {
                print_commit(&mut out, &graph, &canvas, &line[nul + 1..], mode);
                pending = None;
            }
        } else if line.starts_with(b"parent ") {
            /* like main.c: extra parents are ignored once add_commit saw some */
            graph.add_parent(Some(&line[7..]));
        } else if line.starts_with(b"    ") {
            if let Some(canvas) = pending.take() {
                print_commit(&mut out, &graph, &canvas, &line[4..], mode);
            }
        }
        if out.len() >= 1 << 16 {
            output.write_all(&out).unwrap();
            out.clear();
        }
    }
    output.write_all(&out).unwrap();
}
