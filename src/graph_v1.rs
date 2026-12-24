//! graph-v1.c — the original graph renderer (`commit-title-graph = v1`).
//!
//! Implementation state for [`crate::graph::Graph`]; the functions below are what the C
//! `struct graph` function pointers pointed to.  They receive the shared [`GraphCore`]
//! (symbol arena + id interner) next to their own state.

use crate::curses::chtype;
use crate::graph::{GraphCanvas, GraphCore, GraphId, GraphSymbol, GRAPH_COLORS};

/* `struct graph_symbol` flags of v1 (after the shared colour/commit/boundary/initial/merge
 * bits, see `GraphSymbol`). */
pub const SYMBOL_BOLD: u32 = 1 << GraphSymbol::IMPL_SHIFT;
pub const SYMBOL_BRANCH: u32 = 1 << (GraphSymbol::IMPL_SHIFT + 1);
pub const SYMBOL_VBRANCH: u32 = 1 << (GraphSymbol::IMPL_SHIFT + 2);
pub const SYMBOL_BRANCHED: u32 = 1 << (GraphSymbol::IMPL_SHIFT + 3);

/// `struct graph_column`.
#[derive(Clone, Copy, Debug, Default)]
pub struct GraphColumn {
    pub symbol: GraphSymbol,
    /// Parent SHA1 ID (C: `char id[SIZEOF_REV]`; `GraphId::NONE` = empty).
    pub id: GraphId,
}

/// `struct graph_row`; `size` is `columns.len()`.
#[derive(Clone, Debug, Default)]
pub struct GraphRow {
    pub columns: Vec<GraphColumn>,
}

/// `struct graph_v1`.
#[derive(Debug, Default)]
pub struct GraphV1 {
    pub row: GraphRow,
    pub parents: GraphRow,
    pub position: usize,
    pub expanded: usize,
    pub id: GraphId,
    pub colors: [usize; GRAPH_COLORS],
    pub has_parents: bool,
    pub is_boundary: bool,
}

/// C `init_graph_v1()` (the state only; `graph::init_graph` wraps it).
pub fn init_graph_v1() -> GraphV1 {
    GraphV1::default()
}

pub fn done_graph_rendering(graph: &mut GraphV1, core: &mut GraphCore) {
    todo!("done_graph_rendering")
}

pub fn graph_add_commit(graph: &mut GraphV1, core: &mut GraphCore, canvas: &mut GraphCanvas, id: &[u8], parents: &[u8], is_boundary: bool) -> bool {
    todo!("graph_add_commit")
}

pub fn graph_add_parent(graph: &mut GraphV1, core: &mut GraphCore, parent: Option<&[u8]>) -> bool {
    todo!("graph_add_parent")
}

pub fn graph_render_parents(graph: &mut GraphV1, core: &mut GraphCore, canvas: &mut GraphCanvas) -> bool {
    todo!("graph_render_parents")
}

pub fn graph_symbol_to_ascii(symbol: GraphSymbol) -> &'static [u8] {
    todo!("graph_symbol_to_ascii")
}

pub fn graph_symbol_to_utf8(symbol: GraphSymbol) -> &'static [u8] {
    todo!("graph_symbol_to_utf8")
}

pub fn graph_symbol_to_chtype(symbol: GraphSymbol) -> [chtype; 2] {
    todo!("graph_symbol_to_chtype")
}
