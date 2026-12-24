//! graph.c / graph.h — the commit graph interface shared by graph-v1 and graph-v2.
//!
//! C has `struct graph` with function pointers and a `private` pointer.  Here [`Graph`] owns
//! the state common to both implementations (the symbol arena and the commit id interner)
//! plus an enum with the implementation state; the C function pointers are methods that
//! dispatch with a `match`, so `main_view.rs`, `draw.rs` and `search.rs` use v1 and v2
//! interchangeably:
//!
//! ```ignore
//! let mut graph = init_graph(GraphDisplay::V2)?;          // Box<Graph>
//! graph.add_commit(&mut commit.graph, &commit.id, ids, is_boundary);
//! graph.add_parent(Some(parent_id));
//! graph.render_parents(&mut commit.graph);
//! for (i, &symbol) in graph.symbols(&commit.graph).iter().enumerate() {
//!     let chars = graph.symbol_to_utf8(symbol);           // draw &chars[(i == 0) as usize..]
//!     let color = symbol.color_id();
//! }
//! ```
//!
//! # Storage
//!
//! * A [`GraphCanvas`] (the per-commit row of symbols) is a `Copy` 8 byte `(start, size)`
//!   range into the graph's symbol arena `Graph.core.symbols`; C has a `malloc`ed array per
//!   commit that is `realloc`ed for every symbol.  A canvas is filled by a single
//!   `render_parents()` call, which appends its symbols at the end of the arena
//!   ([`GraphCore::canvas_begin`] / [`GraphCore::canvas_append_symbol`]).  Canvases are
//!   never freed individually; the arena goes away with the graph (`done()`).
//! * A [`GraphSymbol`] is a `u32` bit set (C: a 4 byte bit field struct).  The colour and
//!   the `commit`/`boundary`/`initial`/`merge` bits are at the same position for v1 and v2;
//!   the remaining bits are private to each implementation.
//! * Commit ids are interned to [`GraphId`] integers ([`GraphIds`]): columns compare and
//!   hash 4 byte integers instead of 40 char strings (C v2: `intern_string()` + a string
//!   keyed colour hash table; v1: `char id[SIZEOF_REV]` per column).

use crate::curses::chtype;
use crate::types::GraphDisplay;

pub const GRAPH_COLORS: usize = 14;
pub const GRAPH_COMMIT_COLOR: i32 = -1;

/// `struct graph_symbol`: one cell (two characters) of the graph.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GraphSymbol(pub u32);

impl GraphSymbol {
    /// `symbol->color` (8 bits).
    pub const COLOR_MASK: u32 = 0xff;
    pub const COMMIT: u32 = 1 << 8;
    pub const BOUNDARY: u32 = 1 << 9;
    pub const INITIAL: u32 = 1 << 10;
    pub const MERGE: u32 = 1 << 11;
    /// First bit available for implementation specific flags.
    pub const IMPL_SHIFT: u32 = 12;

    #[inline]
    pub const fn color(self) -> u32 {
        self.0 & Self::COLOR_MASK
    }
    #[inline]
    pub fn set_color(&mut self, color: usize) {
        self.0 = (self.0 & !Self::COLOR_MASK) | (color as u32 & Self::COLOR_MASK);
    }
    #[inline]
    pub const fn commit(self) -> bool {
        self.0 & Self::COMMIT != 0
    }
    #[inline]
    pub const fn boundary(self) -> bool {
        self.0 & Self::BOUNDARY != 0
    }
    #[inline]
    pub const fn initial(self) -> bool {
        self.0 & Self::INITIAL != 0
    }
    #[inline]
    pub const fn merge(self) -> bool {
        self.0 & Self::MERGE != 0
    }
    /// Test implementation specific or shared flag bits (any of `bits`).
    #[inline]
    pub const fn has(self, bits: u32) -> bool {
        self.0 & bits != 0
    }
    /// Set or clear flag bits.
    #[inline]
    pub fn set(&mut self, bits: u32, value: bool) {
        if value {
            self.0 |= bits;
        } else {
            self.0 &= !bits;
        }
    }
    /// The colour id passed to the symbol iterator: `GRAPH_COMMIT_COLOR` for the commit
    /// symbol, else the branch colour.
    #[inline]
    pub const fn color_id(self) -> i32 {
        if self.commit() {
            GRAPH_COMMIT_COLOR
        } else {
            self.color() as i32
        }
    }
}

/// `struct graph_canvas`: the symbols of one row, as a range of the graph's symbol arena.
/// `GraphCanvas::default()` is the empty canvas (C: zeroed).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GraphCanvas {
    /// Index of the first symbol in `Graph.core.symbols`.
    pub start: u32,
    /// The width of the graph array.
    pub size: u32,
}

/// Interned commit id.  Ids are equal iff their `GraphId`s are equal.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct GraphId(pub u32);

impl GraphId {
    /// No id (C: `NULL` / empty string).
    pub const NONE: GraphId = GraphId(0);

    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }
    #[inline]
    pub const fn is_some(self) -> bool {
        self.0 != 0
    }
    /// Dense index (`id - 1`) for side tables such as the id -> colour map.
    #[inline]
    pub const fn index(self) -> usize {
        (self.0 - 1) as usize
    }
}

/// Commit id interner (C: `intern_string()` in graph-v2.c).  Ids are numbered 1, 2, 3 ... in
/// order of first appearance, so `GraphId::index()` can index a `Vec` side table.
pub struct GraphIds {
    /// All id strings, concatenated.
    bytes: Vec<u8>,
    /// `(offset, length)` of id `n + 1` in `bytes`.
    spans: Vec<(u32, u32)>,
    /// Open addressing hash table of ids (0 = free slot); the size is a power of two.
    table: Vec<u32>,
}

#[inline]
fn hash_id(id: &[u8]) -> u64 {
    /* Ids are (mostly) hex strings: mix 8 bytes at a time. */
    const K: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut hash: u64 = id.len() as u64;
    let mut chunks = id.chunks_exact(8);
    for chunk in &mut chunks {
        let word = u64::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7]]);
        hash = (hash.rotate_left(5) ^ word).wrapping_mul(K);
    }
    for &byte in chunks.remainder() {
        hash = (hash.rotate_left(5) ^ byte as u64).wrapping_mul(K);
    }
    hash ^ (hash >> 32)
}

impl GraphIds {
    pub const fn new() -> GraphIds {
        GraphIds { bytes: Vec::new(), spans: Vec::new(), table: Vec::new() }
    }

    /// Number of distinct ids interned so far.
    #[inline]
    pub fn len(&self) -> usize {
        self.spans.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// The id string of `id` (`b""` for `GraphId::NONE`).
    #[inline]
    pub fn get(&self, id: GraphId) -> &[u8] {
        if id.is_none() {
            return b"";
        }
        let (offset, len) = self.spans[id.index()];
        &self.bytes[offset as usize..(offset + len) as usize]
    }

    /// Look up `id` without interning it.
    pub fn find(&self, id: &[u8]) -> Option<GraphId> {
        if self.table.is_empty() {
            return None;
        }
        let mask = self.table.len() - 1;
        let mut slot = hash_id(id) as usize & mask;
        loop {
            let entry = self.table[slot];
            if entry == 0 {
                return None;
            }
            if self.get(GraphId(entry)) == id {
                return Some(GraphId(entry));
            }
            slot = (slot + 1) & mask;
        }
    }

    /// Intern `id` (any byte string, including the empty one, gets its own non-NONE id).
    pub fn intern(&mut self, id: &[u8]) -> GraphId {
        if (self.spans.len() + 1) * 2 > self.table.len() {
            self.grow();
        }
        let mask = self.table.len() - 1;
        let mut slot = hash_id(id) as usize & mask;
        loop {
            let entry = self.table[slot];
            if entry == 0 {
                break;
            }
            if self.get(GraphId(entry)) == id {
                return GraphId(entry);
            }
            slot = (slot + 1) & mask;
        }

        let offset = self.bytes.len();
        assert!(offset + id.len() <= u32::MAX as usize && self.spans.len() < (u32::MAX - 1) as usize, "graph id table overflow");
        self.bytes.extend_from_slice(id);
        self.spans.push((offset as u32, id.len() as u32));
        let new_id = self.spans.len() as u32;
        self.table[slot] = new_id;
        GraphId(new_id)
    }

    /// C `intern_string(str)` with `NULL` -> `NULL`.
    #[inline]
    pub fn intern_opt(&mut self, id: Option<&[u8]>) -> GraphId {
        match id {
            Some(id) => self.intern(id),
            None => GraphId::NONE,
        }
    }

    fn grow(&mut self) {
        let size = (self.table.len() * 2).max(1024);
        let mask = size - 1;
        let mut table = vec![0u32; size];
        for index in 0..self.spans.len() {
            let id = GraphId(index as u32 + 1);
            let mut slot = hash_id(self.get(id)) as usize & mask;
            while table[slot] != 0 {
                slot = (slot + 1) & mask;
            }
            table[slot] = id.0;
        }
        self.table = table;
    }

    /// Forget all ids (C: `htab_empty(intern_string_htab)`).
    pub fn clear(&mut self) {
        self.bytes.clear();
        self.spans.clear();
        self.table.clear();
    }
}

impl Default for GraphIds {
    fn default() -> GraphIds {
        GraphIds::new()
    }
}

/// The graph state shared by both implementations.
pub struct GraphCore {
    /// Symbol arena: the canvases of all rows, in rendering order.
    pub symbols: Vec<GraphSymbol>,
    /// Commit id interner.
    pub ids: GraphIds,
}

impl GraphCore {
    pub const fn new() -> GraphCore {
        GraphCore { symbols: Vec::new(), ids: GraphIds::new() }
    }

    /// Start filling `canvas`: it becomes an empty range at the end of the arena.
    #[inline]
    pub fn canvas_begin(&mut self, canvas: &mut GraphCanvas) {
        canvas.start = self.symbols.len() as u32;
        canvas.size = 0;
    }

    /// C `graph_canvas_append_symbol()`.  `canvas` must be the canvas most recently passed
    /// to [`GraphCore::canvas_begin`].
    #[inline]
    pub fn canvas_append_symbol(&mut self, canvas: &mut GraphCanvas, symbol: GraphSymbol) {
        debug_assert_eq!(canvas.start as usize + canvas.size as usize, self.symbols.len());
        self.symbols.push(symbol);
        canvas.size += 1;
    }

    /// `canvas->symbols[0 .. canvas->size]`.
    #[inline]
    pub fn canvas_symbols(&self, canvas: &GraphCanvas) -> &[GraphSymbol] {
        &self.symbols[canvas.start as usize..(canvas.start + canvas.size) as usize]
    }
}

impl Default for GraphCore {
    fn default() -> GraphCore {
        GraphCore::new()
    }
}

/// The implementation specific state (C: `graph->private`).
pub enum GraphImpl {
    V1(Box<crate::graph_v1::GraphV1>),
    V2(Box<crate::graph_v2::GraphV2>),
}

/// `struct graph`.
pub struct Graph {
    pub core: GraphCore,
    pub imp: GraphImpl,
}

/// `graph_symbol_iterator_fn` minus the `void *data`: `(graph, symbol, color_id, first)`;
/// return true to stop.
pub type GraphSymbolIteratorFn<'a> = &'a mut dyn FnMut(&Graph, GraphSymbol, i32, bool) -> bool;

impl Graph {
    /// Which implementation this is.
    pub fn display(&self) -> GraphDisplay {
        match self.imp {
            GraphImpl::V1(_) => GraphDisplay::V1,
            GraphImpl::V2(_) => GraphDisplay::V2,
        }
    }

    /// `graph->done(graph)`: free the graph, its canvases and interned ids.
    pub fn done(self: Box<Self>) {
        drop(self);
    }

    /// `graph->done_rendering(graph)`: release the row buffers once all commits are read.
    /// The canvases stay valid.
    pub fn done_rendering(&mut self) {
        match &mut self.imp {
            GraphImpl::V1(graph) => crate::graph_v1::done_graph_rendering(graph, &mut self.core),
            GraphImpl::V2(graph) => crate::graph_v2::done_graph_rendering(graph, &mut self.core),
        }
    }

    /// `graph->add_commit(graph, canvas, id, parents, is_boundary)`.  `parents` is the rest
    /// of the `commit ` line starting at the commit id: the parents are the space separated
    /// words after the first space.
    pub fn add_commit(&mut self, canvas: &mut GraphCanvas, id: &[u8], parents: &[u8], is_boundary: bool) -> bool {
        match &mut self.imp {
            GraphImpl::V1(graph) => crate::graph_v1::graph_add_commit(graph, &mut self.core, canvas, id, parents, is_boundary),
            GraphImpl::V2(graph) => crate::graph_v2::graph_add_commit(graph, &mut self.core, canvas, id, parents, is_boundary),
        }
    }

    /// `graph->add_parent(graph, parent)`; `None` is C `NULL`.
    pub fn add_parent(&mut self, parent: Option<&[u8]>) -> bool {
        match &mut self.imp {
            GraphImpl::V1(graph) => crate::graph_v1::graph_add_parent(graph, &mut self.core, parent),
            GraphImpl::V2(graph) => crate::graph_v2::graph_add_parent(graph, &mut self.core, parent),
        }
    }

    /// `graph->render_parents(graph, canvas)`: generate the symbols of the current commit
    /// into `canvas`.
    pub fn render_parents(&mut self, canvas: &mut GraphCanvas) -> bool {
        match &mut self.imp {
            GraphImpl::V1(graph) => crate::graph_v1::graph_render_parents(graph, &mut self.core, canvas),
            GraphImpl::V2(graph) => crate::graph_v2::graph_render_parents(graph, &mut self.core, canvas),
        }
    }

    /// `graph->is_merge(canvas)`: `canvas->symbols->merge` (false for an empty canvas).
    #[inline]
    pub fn is_merge(&self, canvas: &GraphCanvas) -> bool {
        self.symbols(canvas).first().is_some_and(|symbol| symbol.merge())
    }

    /// The symbols of `canvas`.
    #[inline]
    pub fn symbols(&self, canvas: &GraphCanvas) -> &[GraphSymbol] {
        self.core.canvas_symbols(canvas)
    }

    /// `graph->foreach_symbol(graph, canvas, fn, data)`.  (Iterating [`Graph::symbols`]
    /// directly with [`GraphSymbol::color_id`] is equivalent and avoids the indirect call.)
    pub fn foreach_symbol(&self, canvas: &GraphCanvas, f: GraphSymbolIteratorFn<'_>) {
        for (i, &symbol) in self.symbols(canvas).iter().enumerate() {
            if f(self, symbol, symbol.color_id(), i == 0) {
                break;
            }
        }
    }

    /// `graph->symbol_to_ascii(symbol)`: two ASCII characters.  For the first symbol of a
    /// row callers skip the first byte (`&chars[first as usize..]`).
    #[inline]
    pub fn symbol_to_ascii(&self, symbol: GraphSymbol) -> &'static [u8] {
        match self.imp {
            GraphImpl::V1(_) => crate::graph_v1::graph_symbol_to_ascii(symbol),
            GraphImpl::V2(_) => crate::graph_v2::graph_symbol_to_ascii(symbol),
        }
    }

    /// `graph->symbol_to_utf8(symbol)`: two characters as UTF-8.  For the first symbol of a
    /// row callers skip the first byte (it is always a single byte space there).
    #[inline]
    pub fn symbol_to_utf8(&self, symbol: GraphSymbol) -> &'static [u8] {
        match self.imp {
            GraphImpl::V1(_) => crate::graph_v1::graph_symbol_to_utf8(symbol),
            GraphImpl::V2(_) => crate::graph_v2::graph_symbol_to_utf8(symbol),
        }
    }

    /// `graph->symbol_to_chtype(symbol)`: two curses characters (C: pointer to a static
    /// `chtype[2]`).
    #[inline]
    pub fn symbol_to_chtype(&self, symbol: GraphSymbol) -> [chtype; 2] {
        match self.imp {
            GraphImpl::V1(_) => crate::graph_v1::graph_symbol_to_chtype(symbol),
            GraphImpl::V2(_) => crate::graph_v2::graph_symbol_to_chtype(symbol),
        }
    }
}

/// C `init_graph(display)`: `None` for `GraphDisplay::NO`.
pub fn init_graph(display: GraphDisplay) -> Option<Box<Graph>> {
    let imp = match display {
        GraphDisplay::V1 => GraphImpl::V1(Box::new(crate::graph_v1::init_graph_v1())),
        GraphDisplay::V2 => GraphImpl::V2(Box::new(crate::graph_v2::init_graph_v2())),
        _ => return None,
    };
    Some(Box::new(Graph { core: GraphCore::new(), imp }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intern_ids() {
        let mut ids = GraphIds::new();
        let a = ids.intern(b"0123456789abcdef0123456789abcdef01234567");
        let b = ids.intern(b"1123456789abcdef0123456789abcdef01234567");
        assert_ne!(a, b);
        assert_eq!(a, ids.intern(b"0123456789abcdef0123456789abcdef01234567"));
        assert_eq!(ids.get(b), b"1123456789abcdef0123456789abcdef01234567");
        assert_eq!(ids.get(GraphId::NONE), b"");
        assert!(ids.find(b"nope").is_none());
        let mut all = Vec::new();
        for i in 0..5000u32 {
            all.push(ids.intern(format!("{:040x}", i.wrapping_mul(2654435761)).as_bytes()));
        }
        for (i, id) in all.iter().enumerate() {
            let text = format!("{:040x}", (i as u32).wrapping_mul(2654435761));
            assert_eq!(ids.get(*id), text.as_bytes());
            assert_eq!(ids.find(text.as_bytes()), Some(*id));
        }
        assert_eq!(ids.len(), 5002);
        assert_eq!(all[10].index(), 12);
    }

    #[test]
    fn canvas_arena() {
        let mut core = GraphCore::new();
        let mut first = GraphCanvas::default();
        let mut second = GraphCanvas::default();
        core.canvas_begin(&mut first);
        core.canvas_append_symbol(&mut first, GraphSymbol(GraphSymbol::COMMIT | 3));
        core.canvas_append_symbol(&mut first, GraphSymbol(5));
        core.canvas_begin(&mut second);
        core.canvas_append_symbol(&mut second, GraphSymbol(GraphSymbol::MERGE | GraphSymbol::COMMIT));
        assert_eq!(core.canvas_symbols(&first).len(), 2);
        assert_eq!(core.canvas_symbols(&first)[0].color_id(), GRAPH_COMMIT_COLOR);
        assert_eq!(core.canvas_symbols(&first)[1].color_id(), 5);
        assert!(core.canvas_symbols(&second)[0].merge());
    }
}
