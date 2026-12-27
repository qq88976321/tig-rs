//! The graph of any history, also of impossible ones: `git log` with a wrong commit-graph or
//! `git replace` can print commits twice, after their parents, or as their own parents.
#![no_main]

use libfuzzer_sys::fuzz_target;
use tig::graph::{init_graph, GraphCanvas, GraphSymbol};
use tig::types::GraphDisplay;

/// Each byte is a commit or a parent of the last commit.
const IS_PARENT: u8 = 0x80;
const IS_BOUNDARY: u8 = 0x40;

fuzz_target!(|data: &[u8]| {
    for display in [GraphDisplay::V1, GraphDisplay::V2, GraphDisplay::V2_HORIZONTAL_CROSSOVER] {
        let mut graph = init_graph(display).unwrap();
        let mut rows = Vec::new();
        let mut rest = data;

        while let Some((&commit, after)) = rest.split_first() {
            let parents = after.iter().take_while(|&&byte| byte & IS_PARENT != 0).count();
            let mut line = format!("{:040x}", commit & 0x3f);
            for parent in &after[..parents] {
                line += &format!(" {:040x}", parent & 0x3f);
            }
            let mut canvas = GraphCanvas::default();
            graph.add_commit(&mut canvas, &line.as_bytes()[..40], line.as_bytes(), commit & IS_BOUNDARY != 0);
            graph.render_parents(&mut canvas);

            let symbols = graph.symbols(&canvas).to_vec();
            assert_eq!(symbols.iter().filter(|symbol| symbol.0 & GraphSymbol::COMMIT != 0).count(), 1);
            for &symbol in &symbols {
                graph.symbol_to_ascii(symbol);
                graph.symbol_to_utf8(symbol);
            }
            rows.push((canvas, symbols));
            rest = &after[parents..];
        }
        // Rows are drawn again when the user scrolls, long after later ones were added.
        for (canvas, symbols) in &rows {
            assert!(graph.symbols(canvas) == &symbols[..]);
        }
    }
});
