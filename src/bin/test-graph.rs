//! test/tools/test-graph.c — render the commit graph for `git log --pretty=raw --parents`
//! output read from stdin (used by the graph tests).
//!
//!     git log --pretty=raw --parents | test-graph [--ascii]

#![allow(dead_code, unused_variables)]

use tig::graph::{init_graph, Graph, GraphCanvas};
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

/// C `print_commit(graph, commit, title)`.
fn print_commit(graph: &Graph, commit: &Commit, title: &[u8], ascii: bool) {
    todo!("print_commit")
}

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let ascii = args.get(1).is_some_and(|arg| arg == "--ascii");

    if unsafe { libc::isatty(libc::STDIN_FILENO) } != 0 {
        tig::die!("%s", USAGE);
    }

    let Some(graph) = init_graph(GraphDisplay::V2) else {
        tig::die!("Failed to allocate graph");
    };

    /* Port of the read loop of test-graph.c main(): `commit ` lines start a commit
     * (add_commit + render_parents), the first indented line is its title. */
    let _ = (graph, ascii, print_commit as fn(&Graph, &Commit, &[u8], bool));
    todo!("test-graph main")
}
