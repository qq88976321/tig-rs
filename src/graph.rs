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

//! graph.c / graph.h — the commit graph interface shared by graph-v1 and graph-v2.
//!
//! C has `struct graph` with function pointers and a `private` pointer.  Here [`Graph`] owns
//! the state common to both implementations (the canvas arena and the commit id interner)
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
//! The C program keeps a `malloc`ed array of 4 byte symbols per commit and `realloc`s it for
//! every symbol; rows are wide (git.git: ~150 symbols on average, 300+ at times), so the
//! canvases dominate the memory of the main view (~600 of ~840 bytes per commit).  Here:
//!
//! * What the outside can observe of a symbol is its two characters, its colour, and for
//!   the commit symbol the `boundary`/`initial`/`merge` bits.  A rendered symbol is therefore
//!   reduced to a *glyph class* (which of the `graph_symbol_to_*()` cases it hits; computed
//!   once by the implementation from the full C bit field) plus the colour: one byte
//!   ([`GraphSymbol::pack`]).
//! * A row differs from the row above in a handful of columns only, so each row is stored
//!   in the byte arena `GraphCore.arena` as a delta against the previous row (runs of
//!   "same as above" + literal bytes), with a full key row every [`KEY_INTERVAL`] rows.
//!   That is ~15-30 bytes per commit instead of ~600.
//! * A [`GraphCanvas`] (C: `struct graph_canvas`) is a `Copy` 8 byte `(start, size)`: the
//!   arena offset of the row record and the number of symbols.  Canvases are never freed
//!   individually; the arena goes away with the graph (`done()`).
//! * [`Graph::symbols`] decodes a row into a one-row cache and hands out a slice of
//!   [`GraphSymbol`]s.  Decoding the row after the cached one (drawing goes top to bottom)
//!   applies a single delta; a random row needs at most `KEY_INTERVAL` of them.
//! * Commit ids are interned to [`GraphId`] integers ([`GraphIds`]): columns compare and
//!   hash 4 byte integers instead of 40 char strings (C v2: `intern_string()` + a string
//!   keyed colour hash table; v1: `char id[SIZEOF_REV]` per column).  The implementations
//!   renumber the few ids that are still referenced from time to time
//!   ([`GraphIds::compact`]), so the interner stays small no matter how long the history is.

use std::cell::UnsafeCell;

use crate::curses::chtype;
use crate::types::GraphDisplay;

pub const GRAPH_COLORS: usize = 14;
pub const GRAPH_COMMIT_COLOR: i32 = -1;

/// One cell (two characters) of a rendered graph row: what is left of C's
/// `struct graph_symbol` once it is rendered.
///
/// * bits 0-7: the colour (`symbol->color`; always 0 for the commit symbol, whose colour
///   is never used: its colour id is `GRAPH_COMMIT_COLOR`),
/// * `COMMIT`, and for the commit symbol `BOUNDARY`/`INITIAL`/`MERGE`.  `MERGE` is also
///   set on the first symbol of a row whenever C's `graph->is_merge(canvas)` is true,
/// * from `IMPL_SHIFT`: the glyph class, an implementation specific index into the
///   implementation's character tables (see `graph_v1.rs`/`graph_v2.rs`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GraphSymbol(pub u32);

impl GraphSymbol {
    /// `symbol->color` (8 bits).
    pub const COLOR_MASK: u32 = 0xff;
    pub const COMMIT: u32 = 1 << 8;
    pub const BOUNDARY: u32 = 1 << 9;
    pub const INITIAL: u32 = 1 << 10;
    pub const MERGE: u32 = 1 << 11;
    /// First bit of the glyph class.
    pub const IMPL_SHIFT: u32 = 12;
    /// Largest glyph class.
    pub const GLYPH_MAX: u32 = 12;

    /// A non-commit symbol of glyph class `glyph` (`<= GLYPH_MAX`) and colour `color`.
    #[inline]
    pub const fn new(glyph: u32, color: u32) -> GraphSymbol {
        GraphSymbol((glyph << Self::IMPL_SHIFT) | (color & Self::COLOR_MASK))
    }

    /// The commit symbol.
    #[inline]
    pub const fn new_commit(boundary: bool, initial: bool, merge: bool) -> GraphSymbol {
        GraphSymbol(Self::COMMIT | ((boundary as u32) << 9) | ((initial as u32) << 10) | ((merge as u32) << 11))
    }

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
    /// The glyph class.
    #[inline]
    pub const fn glyph(self) -> usize {
        ((self.0 >> Self::IMPL_SHIFT) & 0xf) as usize
    }
    /// Test flag bits (any of `bits`).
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

    /// The one byte arena form: `glyph << 4 | colour` (at most `0xcd`) or, for the commit
    /// symbol, `0xd0 | merge << 2 | initial << 1 | boundary`.
    #[inline]
    pub const fn pack(self) -> u8 {
        if self.commit() {
            (PACKED_COMMIT as u32 | ((self.0 >> 9) & 7)) as u8
        } else {
            ((((self.0 >> Self::IMPL_SHIFT) & 0xf) << 4) | (self.0 & 0xf)) as u8
        }
    }

    /// Inverse of [`GraphSymbol::pack`].
    #[inline]
    pub const fn unpack(byte: u8) -> GraphSymbol {
        if byte >= PACKED_COMMIT {
            GraphSymbol(Self::COMMIT | ((byte as u32 & 7) << 9))
        } else {
            GraphSymbol(((byte as u32 >> 4) << Self::IMPL_SHIFT) | (byte as u32 & 0xf))
        }
    }
}

/// First packed value of the commit symbol.
const PACKED_COMMIT: u8 = 0xd0;

const _: () = assert!(GRAPH_COLORS <= 16 && (GraphSymbol::GLYPH_MAX << 4 | 0xf) < PACKED_COMMIT as u32);

/// `struct graph_canvas`: the symbols of one row, as a reference into the graph's canvas
/// arena.  `GraphCanvas::default()` is the empty canvas (C: zeroed).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GraphCanvas {
    /// Offset of the row record in the arena (meaningless while `size` is 0).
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

    /// Forget all ids except those yielded by `live`, which are renumbered 1, 2, ... in the
    /// order of their old numbers.  Returns the mapping: `remap[old.0 as usize]` is the new
    /// number (0 for a forgotten id and for `GraphId::NONE`).
    ///
    /// An id is only ever needed again while a graph column (or the colour map) refers to
    /// it; renumbering those keeps the interner, and every table indexed by `GraphId`, at
    /// the size of the graph's width instead of the size of the history.
    pub fn compact(&mut self, live: impl IntoIterator<Item = GraphId>) -> Vec<u32> {
        let mut remap = vec![0u32; self.spans.len() + 1];
        for id in live {
            remap[id.0 as usize] = 1;
        }
        remap[0] = 0;

        let mut ids = GraphIds::new();
        for old in 1..remap.len() {
            if remap[old] != 0 {
                remap[old] = ids.intern(self.get(GraphId(old as u32))).0;
            }
        }
        *self = ids;
        remap
    }
}

impl Default for GraphIds {
    fn default() -> GraphIds {
        GraphIds::new()
    }
}

/*
 * The canvas arena.
 */

/// A full row is stored at least every `KEY_INTERVAL` rows, which bounds the number of
/// deltas needed to decode any row.
pub const KEY_INTERVAL: u32 = 32;

/* Row record: header byte, LEB128 width, then
 *  - key row:   `width` packed symbols;
 *  - delta row: LEB128 distance back to the base record, then until `width` symbols are
 *               produced: LEB128 count of symbols equal to the base row at the same
 *               position, LEB128 count of literal symbols, the literal symbols. */
const RECORD_MERGE: u8 = 1 << 0;
const RECORD_KEY: u8 = 1 << 1;

#[inline]
fn put_varint(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

#[inline]
fn get_varint(data: &[u8], pos: &mut usize) -> u32 {
    let mut value = 0u32;
    let mut shift = 0;
    loop {
        let byte = data[*pos];
        *pos += 1;
        value |= ((byte & 0x7f) as u32) << shift;
        if byte < 0x80 {
            return value;
        }
        shift += 7;
    }
}

/// The row most recently decoded by [`GraphCore::canvas_symbols`].
struct DecodeCache {
    /// Record offset of the decoded row (`u32::MAX`: nothing decoded).
    start: u32,
    /// The decoded row in packed form (the delta base for the next record).
    packed: Vec<u8>,
    /// The decoded row.
    symbols: Vec<GraphSymbol>,
}

/// The graph state shared by both implementations.
pub struct GraphCore {
    /// Canvas arena: the row records of all canvases, in rendering order.
    arena: Vec<u8>,
    /// The row being rendered, packed (between `canvas_begin()` and `canvas_end()`).
    row: Vec<u8>,
    /// The packed symbols of the last record in the arena and its offset.
    last: Vec<u8>,
    last_start: u32,
    /// Number of delta records since the last key row.
    chain: u32,
    /// Number of records (statistics).
    records: usize,
    cache: UnsafeCell<DecodeCache>,
    /// Commit id interner.
    pub ids: GraphIds,
}

impl GraphCore {
    pub const fn new() -> GraphCore {
        GraphCore {
            arena: Vec::new(),
            row: Vec::new(),
            last: Vec::new(),
            last_start: u32::MAX,
            chain: 0,
            records: 0,
            cache: UnsafeCell::new(DecodeCache { start: u32::MAX, packed: Vec::new(), symbols: Vec::new() }),
            ids: GraphIds::new(),
        }
    }

    /// Start rendering into `canvas`.  Like in C, where symbols are appended to
    /// `canvas->symbols`, rendering into a canvas that already has symbols appends to them.
    #[inline]
    pub fn canvas_begin(&mut self, canvas: &GraphCanvas) {
        self.row.clear();
        if canvas.size != 0 {
            self.canvas_reload(canvas);
        }
    }

    #[cold]
    fn canvas_reload(&mut self, canvas: &GraphCanvas) {
        let symbols = self.canvas_symbols(canvas);
        let mut row = Vec::with_capacity(symbols.len());
        row.extend(symbols.iter().map(|symbol| symbol.pack()));
        self.row = row;
    }

    /// C `graph_canvas_append_symbol()`: append to the row started by `canvas_begin()`.
    #[inline]
    pub fn canvas_append_symbol(&mut self, symbol: GraphSymbol) {
        self.row.push(symbol.pack());
    }

    /// `canvas_append_symbol()` for symbols that are already packed.
    #[inline]
    pub fn canvas_append_packed(&mut self, symbols: &[u8]) {
        self.row.extend_from_slice(symbols);
    }

    /// Number of symbols of the row being rendered.
    #[inline]
    pub fn canvas_width(&self) -> usize {
        self.row.len()
    }

    /// Store the row started by `canvas_begin()` and make `canvas` refer to it.
    /// `is_merge` is what C's `graph->is_merge(canvas)` returns for the row (the `merge` bit
    /// of the full first symbol); it is ignored when the canvas already had symbols.
    pub fn canvas_end(&mut self, canvas: &mut GraphCanvas, is_merge: bool) {
        let is_merge = if canvas.size != 0 { self.canvas_is_merge(canvas) } else { is_merge };
        let start = self.arena.len();
        let width = self.row.len();
        assert!(start < (u32::MAX - 16) as usize && width < (u32::MAX / 2) as usize, "graph canvas arena overflow");

        let mut header = if is_merge { RECORD_MERGE } else { 0 };
        let delta = self.last_start != u32::MAX && self.chain < KEY_INTERVAL && self.encode_delta(header, start);
        if delta {
            self.chain += 1;
        } else {
            header |= RECORD_KEY;
            self.arena.push(header);
            put_varint(&mut self.arena, width as u32);
            self.arena.extend_from_slice(&self.row);
            self.chain = 0;
        }

        std::mem::swap(&mut self.last, &mut self.row);
        self.last_start = start as u32;
        self.records += 1;
        canvas.start = start as u32;
        canvas.size = width as u32;
    }

    /// Append the delta record of `self.row` against `self.last`.  Returns false (nothing
    /// appended) when a key row would not be bigger.
    fn encode_delta(&mut self, header: u8, start: usize) -> bool {
        let GraphCore { arena, row, last, .. } = self;
        let width = row.len();
        let common = width.min(last.len());

        arena.push(header);
        put_varint(arena, width as u32);
        put_varint(arena, start as u32 - self.last_start);
        let ops = arena.len();

        let mut pos = 0;
        while pos < width {
            /* Symbols equal to the row above. */
            let copy_start = pos;
            while pos < common && row[pos] == last[pos] {
                pos += 1;
            }
            let copy = pos - copy_start;
            /* Literals: up to the next run of at least 3 equal symbols (shorter runs cost
             * as much as the literals they save). */
            let literal_start = pos;
            let mut equal = 0;
            while pos < width {
                if pos < common && row[pos] == last[pos] {
                    equal += 1;
                    if equal == 3 {
                        pos -= 2;
                        break;
                    }
                } else {
                    equal = 0;
                }
                pos += 1;
            }
            put_varint(arena, copy as u32);
            put_varint(arena, (pos - literal_start) as u32);
            arena.extend_from_slice(&row[literal_start..pos]);
        }

        if arena.len() - ops > width {
            arena.truncate(start);
            return false;
        }
        true
    }

    /// Decode the record at `start` into the cache.
    fn decode(&self, start: u32) -> &DecodeCache {
        /* SAFETY: the cache is only touched here; the graph is used from one thread and
         * slices handed out by `canvas_symbols()` are documented to be invalidated by the
         * next call. */
        let cache = unsafe { &mut *self.cache.get() };
        if cache.start == start {
            return cache;
        }

        /* Walk back to the key row or to the cached row. */
        let mut chain = [0u32; KEY_INTERVAL as usize + 1];
        let mut depth = 0;
        let mut record = start;
        loop {
            chain[depth] = record;
            depth += 1;
            let data = &self.arena[record as usize..];
            if data[0] & RECORD_KEY != 0 {
                break;
            }
            let mut pos = 1;
            get_varint(data, &mut pos);
            record -= get_varint(data, &mut pos);
            if record == cache.start {
                break;
            }
        }

        let packed = &mut cache.packed;
        for &record in chain[..depth].iter().rev() {
            let data = &self.arena[record as usize..];
            let mut pos = 1;
            let width = get_varint(data, &mut pos) as usize;
            if data[0] & RECORD_KEY != 0 {
                packed.clear();
                packed.extend_from_slice(&data[pos..pos + width]);
                continue;
            }
            get_varint(data, &mut pos);
            packed.resize(width, 0);
            let mut column = 0;
            while column < width {
                column += get_varint(data, &mut pos) as usize;
                let literals = get_varint(data, &mut pos) as usize;
                packed[column..column + literals].copy_from_slice(&data[pos..pos + literals]);
                column += literals;
                pos += literals;
            }
        }

        cache.symbols.clear();
        cache.symbols.extend(packed.iter().map(|&byte| GraphSymbol::unpack(byte)));
        if self.arena[start as usize] & RECORD_MERGE != 0 {
            if let Some(first) = cache.symbols.first_mut() {
                first.0 |= GraphSymbol::MERGE;
            }
        }
        cache.start = start;
        cache
    }

    /// `canvas->symbols[0 .. canvas->size]`.  The slice is valid until the next
    /// `canvas_symbols()` call for another canvas.
    #[inline]
    pub fn canvas_symbols(&self, canvas: &GraphCanvas) -> &[GraphSymbol] {
        if canvas.size == 0 {
            return &[];
        }
        &self.decode(canvas.start).symbols
    }

    /// C `graph->is_merge(canvas)`: `canvas->symbols->merge` (false for an empty canvas).
    #[inline]
    pub fn canvas_is_merge(&self, canvas: &GraphCanvas) -> bool {
        canvas.size != 0 && self.arena[canvas.start as usize] & RECORD_MERGE != 0
    }

    /// Bytes used by the canvases (statistics).
    pub fn memory_usage(&self) -> usize {
        self.arena.len()
    }

    /// Number of rows stored (statistics).
    pub fn rows(&self) -> usize {
        self.records
    }

    /// Release what is only needed while rendering (the canvases stay valid).
    pub fn done_rendering(&mut self) {
        self.row = Vec::new();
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
    /// Upstream PR #945 (`commit-title-graph = v2-horizontal-crossover`, C
    /// `init_graph_v2(true)`): graph v2 with the `*_horiz` symbol functions and recoloured
    /// cross-overs.
    horizontal: bool,
    /// The row last handed out in horizontal cross-over mode.
    recolored: UnsafeCell<RecolorCache>,
}

/// C `graph_symbol_recolor()` rewrites `canvas->symbols` in place.  The canvases here are
/// delta coded against each other, so the recoloured row is a copy.
struct RecolorCache {
    /// `GraphCanvas::start` of the row in `symbols`; `u32::MAX`: none.
    start: u32,
    symbols: Vec<GraphSymbol>,
}

/// `graph_symbol_iterator_fn` minus the `void *data`: `(graph, symbol, color_id, first)`;
/// return true to stop.
pub type GraphSymbolIteratorFn<'a> = &'a mut dyn FnMut(&Graph, GraphSymbol, i32, bool) -> bool;

impl Graph {
    /// Which implementation this is.
    pub fn display(&self) -> GraphDisplay {
        match self.imp {
            GraphImpl::V1(_) => GraphDisplay::V1,
            GraphImpl::V2(_) if self.horizontal => GraphDisplay::V2_HORIZONTAL_CROSSOVER,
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
        self.core.done_rendering();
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
        self.core.canvas_is_merge(canvas)
    }

    /// The symbols of `canvas` (decoded into the graph's one-row cache: the slice is valid
    /// until `symbols()`/`foreach_symbol()` is called for another canvas of this graph).
    #[inline]
    pub fn symbols(&self, canvas: &GraphCanvas) -> &[GraphSymbol] {
        if self.horizontal {
            return self.symbols_horiz(canvas);
        }
        self.core.canvas_symbols(canvas)
    }

    /// C `graph_foreach_symbol_horiz()`: the symbols of `canvas` after
    /// `graph_symbol_recolor()`.
    #[cold]
    #[inline(never)]
    fn symbols_horiz(&self, canvas: &GraphCanvas) -> &[GraphSymbol] {
        if canvas.size == 0 {
            return &[];
        }
        /* SAFETY: as for the decode cache: one thread, and the slice handed out is
         * documented to be invalidated by the next call. */
        let cache = unsafe { &mut *self.recolored.get() };
        if cache.start != canvas.start {
            cache.symbols.clear();
            cache.symbols.extend_from_slice(self.core.canvas_symbols(canvas));
            crate::graph_v2::graph_symbol_recolor(&mut cache.symbols);
            cache.start = canvas.start;
        }
        &cache.symbols
    }

    /// `graph->foreach_symbol(graph, canvas, fn, data)`.  (Iterating [`Graph::symbols`]
    /// directly with [`GraphSymbol::color_id`] is equivalent and avoids the indirect call.)
    pub fn foreach_symbol(&self, canvas: &GraphCanvas, f: GraphSymbolIteratorFn<'_>) {
        for i in 0..canvas.size as usize {
            /* Re-fetched for every symbol (a cache hit) in case `f` looks at another row. */
            let symbol = self.symbols(canvas)[i];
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
            GraphImpl::V2(_) if self.horizontal => crate::graph_v2::graph_symbol_to_ascii_horiz(symbol),
            GraphImpl::V2(_) => crate::graph_v2::graph_symbol_to_ascii(symbol),
        }
    }

    /// `graph->symbol_to_utf8(symbol)`: two characters as UTF-8.  For the first symbol of a
    /// row callers skip the first byte (it is always a single byte space there).
    #[inline]
    pub fn symbol_to_utf8(&self, symbol: GraphSymbol) -> &'static [u8] {
        match self.imp {
            GraphImpl::V1(_) => crate::graph_v1::graph_symbol_to_utf8(symbol),
            GraphImpl::V2(_) if self.horizontal => crate::graph_v2::graph_symbol_to_utf8_horiz(symbol),
            GraphImpl::V2(_) => crate::graph_v2::graph_symbol_to_utf8(symbol),
        }
    }

    /// `graph->symbol_to_chtype(symbol)`: two curses characters (C: pointer to a static
    /// `chtype[2]`).
    #[inline]
    pub fn symbol_to_chtype(&self, symbol: GraphSymbol) -> [chtype; 2] {
        match self.imp {
            GraphImpl::V1(_) => crate::graph_v1::graph_symbol_to_chtype(symbol),
            GraphImpl::V2(_) if self.horizontal => crate::graph_v2::graph_symbol_to_chtype_horiz(symbol),
            GraphImpl::V2(_) => crate::graph_v2::graph_symbol_to_chtype(symbol),
        }
    }
}

/// C `init_graph(display)`: `None` for `GraphDisplay::NO`.
pub fn init_graph(display: GraphDisplay) -> Option<Box<Graph>> {
    let imp = match display {
        GraphDisplay::V1 => GraphImpl::V1(Box::new(crate::graph_v1::init_graph_v1())),
        GraphDisplay::V2 | GraphDisplay::V2_HORIZONTAL_CROSSOVER => GraphImpl::V2(Box::new(crate::graph_v2::init_graph_v2())),
        _ => return None,
    };
    Some(Box::new(Graph {
        core: GraphCore::new(),
        imp,
        horizontal: display == GraphDisplay::V2_HORIZONTAL_CROSSOVER,
        recolored: UnsafeCell::new(RecolorCache { start: u32::MAX, symbols: Vec::new() }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intern_ids() {
        const IDS: u32 = if cfg!(miri) { 600 } else { 5000 };

        let mut ids = GraphIds::new();
        let a = ids.intern(b"0123456789abcdef0123456789abcdef01234567");
        let b = ids.intern(b"1123456789abcdef0123456789abcdef01234567");
        assert_ne!(a, b);
        assert_eq!(a, ids.intern(b"0123456789abcdef0123456789abcdef01234567"));
        assert_eq!(ids.get(b), b"1123456789abcdef0123456789abcdef01234567");
        assert_eq!(ids.get(GraphId::NONE), b"");
        assert!(ids.find(b"nope").is_none());
        let mut all = Vec::new();
        for i in 0..IDS {
            all.push(ids.intern(format!("{:040x}", i.wrapping_mul(2654435761)).as_bytes()));
        }
        for (i, id) in all.iter().enumerate() {
            let text = format!("{:040x}", (i as u32).wrapping_mul(2654435761));
            assert_eq!(ids.get(*id), text.as_bytes());
            assert_eq!(ids.find(text.as_bytes()), Some(*id));
        }
        assert_eq!(ids.len(), IDS as usize + 2);
        assert_eq!(all[10].index(), 12);
    }

    #[test]
    fn canvas_arena() {
        let mut core = GraphCore::new();
        let mut first = GraphCanvas::default();
        let mut second = GraphCanvas::default();
        core.canvas_begin(&first);
        core.canvas_append_symbol(GraphSymbol::new(4, 3));
        core.canvas_append_symbol(GraphSymbol::new(0, 5));
        core.canvas_end(&mut first, false);
        core.canvas_begin(&second);
        core.canvas_append_symbol(GraphSymbol::new_commit(false, false, true));
        core.canvas_end(&mut second, true);
        assert_eq!(core.canvas_symbols(&first)[0].color_id(), 3);
        assert_eq!(core.canvas_symbols(&first).len(), 2);
        assert_eq!(core.canvas_symbols(&first)[1].color_id(), 5);
        assert_eq!(core.canvas_symbols(&second)[0].color_id(), GRAPH_COMMIT_COLOR);
        assert!(core.canvas_symbols(&second)[0].merge());
        assert!(core.canvas_is_merge(&second) && !core.canvas_is_merge(&first));
    }
}
