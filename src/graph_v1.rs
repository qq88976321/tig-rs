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

//! graph-v1.c — the original graph renderer (`commit-title-graph = v1`).
//!
//! Implementation state for [`crate::graph::Graph`]; the functions below are what the C
//! `struct graph` function pointers pointed to.  They receive the shared [`GraphCore`]
//! (canvas arena + id interner) next to their own state.
//!
//! Differences from the C code (the output is identical):
//!
//! * Column ids are [`GraphId`] integers instead of `char id[SIZEOF_REV]` compared with
//!   `strcmp()`; the empty id (`!graph_column_has_commit()`) is `GraphId::NONE`.
//! * A rendered symbol is appended to the canvas as its glyph class + colour (see
//!   `graph.rs`), not as the bit field.  The bit field itself ([`Symbol`]) lives on in the
//!   row's columns, where C keeps (and reuses) it too.
//! * Ids that no column refers to any more are forgotten (`graph_compact_ids()`).

use crate::curses::{chtype, ACS_BTEE, ACS_HLINE, ACS_LRCORNER, ACS_RTEE, ACS_URCORNER, ACS_VLINE};
use crate::graph::{GraphCanvas, GraphCore, GraphId, GraphSymbol, GRAPH_COLORS};
use crate::string::{cstr, isspace, memchr};
use crate::repo::repo_sizeof_rev;

/* `struct graph_symbol` of graph-v1.c as bits of a [`Symbol`].  The colour and the
 * commit/boundary/initial/merge flags are where `GraphSymbol` has them. */
pub const SYMBOL_COLOR_MASK: u32 = GraphSymbol::COLOR_MASK;
pub const SYMBOL_COMMIT: u32 = GraphSymbol::COMMIT;
pub const SYMBOL_BOUNDARY: u32 = GraphSymbol::BOUNDARY;
pub const SYMBOL_INITIAL: u32 = GraphSymbol::INITIAL;
pub const SYMBOL_MERGE: u32 = GraphSymbol::MERGE;
/// Never set (as in C).
pub const SYMBOL_BOLD: u32 = 1 << 12;
pub const SYMBOL_BRANCH: u32 = 1 << 13;
pub const SYMBOL_VBRANCH: u32 = 1 << 14;
pub const SYMBOL_BRANCHED: u32 = 1 << 15;

/// `struct graph_symbol` of graph-v1.c: the colour plus the `SYMBOL_*` flags.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Symbol(pub u32);

impl Symbol {
    #[inline]
    pub const fn has(self, bits: u32) -> bool {
        self.0 & bits != 0
    }
    #[inline]
    fn set(&mut self, bits: u32, value: bool) {
        if value {
            self.0 |= bits;
        } else {
            self.0 &= !bits;
        }
    }
    #[inline]
    fn set_color(&mut self, color: usize) {
        self.0 = (self.0 & !SYMBOL_COLOR_MASK) | (color as u32 & SYMBOL_COLOR_MASK);
    }
}

/* Glyph classes: the cases of `graph_symbol_to_utf8()` for a symbol that is not the
 * commit, in the order they are tested. */
pub const GLYPH_BLANK: u8 = 0;
pub const GLYPH_MERGE_BRANCH: u8 = 1;
pub const GLYPH_MERGE_VBRANCH: u8 = 2;
pub const GLYPH_MERGE: u8 = 3;
pub const GLYPH_BRANCHED_VBRANCH: u8 = 4;
pub const GLYPH_BRANCHED: u8 = 5;
pub const GLYPH_BRANCH_VBRANCH: u8 = 6;
pub const GLYPH_BRANCH: u8 = 7;
pub const GLYPH_VBRANCH: u8 = 8;
const GLYPHS: usize = 9;

/// `struct graph_column`.
#[derive(Clone, Copy, Debug, Default)]
pub struct GraphColumn {
    pub symbol: Symbol,
    /// Parent SHA1 ID (C: `char id[SIZEOF_REV]`; `GraphId::NONE` = empty).
    pub id: GraphId,
}

/// `struct graph_row`; `size` is `columns.len()`.
#[derive(Clone, Debug, Default)]
pub struct GraphRow {
    pub columns: Vec<GraphColumn>,
}

/// The interner is compacted when it holds this many ids (at least).
const COMPACT_MIN: usize = 4096;

/// `struct graph_v1`.  (C's `canvas` member, set by `graph_add_commit()` and used by
/// `graph_render_parents()` instead of its own argument, is not kept: every caller passes
/// the same canvas to both.)
#[derive(Clone, Debug)]
pub struct GraphV1 {
    pub row: GraphRow,
    pub parents: GraphRow,
    pub position: usize,
    pub expanded: usize,
    pub id: GraphId,
    pub colors: [usize; GRAPH_COLORS],
    pub has_parents: bool,
    pub is_boundary: bool,
    /// Compact the interner when it has grown to this many ids.
    compact_at: usize,
}

impl Default for GraphV1 {
    fn default() -> GraphV1 {
        GraphV1 {
            row: GraphRow::default(),
            parents: GraphRow::default(),
            position: 0,
            expanded: 0,
            id: GraphId::NONE,
            colors: [0; GRAPH_COLORS],
            has_parents: false,
            is_boundary: false,
            compact_at: COMPACT_MIN,
        }
    }
}

/// C `init_graph_v1()` (the state only; `graph::init_graph` wraps it).
pub fn init_graph_v1() -> GraphV1 {
    GraphV1::default()
}

/// The id `string_copy_rev()` would store for `src`: up to the first blank or NUL, at most
/// `REPO_INFO_SIZEOF_REV - 1` bytes; empty -> `GraphId::NONE`.
#[inline]
fn intern_rev(core: &mut GraphCore, src: &[u8]) -> GraphId {
    let max = repo_sizeof_rev() - 1;
    let length = src.iter().take(max).position(|&c| c == 0 || isspace(c)).unwrap_or(src.len().min(max));

    if length == 0 {
        GraphId::NONE
    } else {
        core.ids.intern(&src[..length])
    }
}

/// Forget the ids no column refers to and renumber the rest (see `GraphIds::compact`).
#[cold]
fn graph_compact_ids(graph: &mut GraphV1, core: &mut GraphCore) {
    let live = graph.row.columns.iter().chain(graph.parents.columns.iter()).map(|column| column.id);
    let remap = core.ids.compact(live.chain([graph.id]));

    for column in graph.row.columns.iter_mut().chain(graph.parents.columns.iter_mut()) {
        column.id = GraphId(remap[column.id.0 as usize]);
    }
    graph.id = GraphId(remap[graph.id.0 as usize]);
    graph.compact_at = COMPACT_MIN.max(core.ids.len() * 4);
}

fn get_free_graph_color(graph: &mut GraphV1) -> usize {
    let mut free_color = 0;

    for i in 0..graph.colors.len() {
        if graph.colors[i] < graph.colors[free_color] {
            free_color = i;
        }
    }

    graph.colors[free_color] += 1;
    free_color
}

/* C `done_graph()` is `Graph::done()`. */

pub fn done_graph_rendering(graph: &mut GraphV1, core: &mut GraphCore) {
    /* C frees the rows and leaves the graph unusable for further commits; here it is as
     * good as new (minus the canvases, which stay valid). */
    *graph = GraphV1::default();
    core.ids.clear();
}

#[inline]
fn graph_column_has_commit(col: &GraphColumn) -> bool {
    col.id.is_some()
}

fn graph_find_column_by_id(row: &GraphRow, id: GraphId) -> usize {
    let mut free_column = row.columns.len();

    for (i, column) in row.columns.iter().enumerate() {
        if !graph_column_has_commit(column) {
            free_column = i;
        } else if column.id == id {
            return i;
        }
    }

    free_column
}

/// C `graph_insert_column(graph, row, pos, id)`; `id` is what `string_copy_rev()` makes of
/// the C argument and `is_boundary` is `graph->is_boundary`.
#[inline]
fn graph_insert_column(is_boundary: bool, row: &mut GraphRow, pos: usize, id: GraphId) {
    let symbol = Symbol(if is_boundary { SYMBOL_BOUNDARY } else { 0 });

    row.columns.insert(pos, GraphColumn { symbol, id });
}

pub fn graph_add_parent(graph: &mut GraphV1, core: &mut GraphCore, parent: Option<&[u8]>) -> bool {
    if graph.has_parents {
        return true;
    }
    /* C callers never pass NULL to v1 except through the generic interface, where it
     * would crash; treat it as the empty id. */
    let parent = intern_rev(core, parent.unwrap_or(b""));
    let pos = graph.parents.columns.len();
    graph_insert_column(graph.is_boundary, &mut graph.parents, pos, parent);
    true
}

#[inline]
fn graph_needs_expansion(graph: &GraphV1) -> bool {
    graph.position + graph.parents.columns.len() > graph.row.columns.len()
}

fn graph_expand(graph: &mut GraphV1) -> bool {
    while graph_needs_expansion(graph) {
        let pos = graph.position + graph.expanded;

        graph_insert_column(graph.is_boundary, &mut graph.row, pos, GraphId::NONE);
        graph.expanded += 1;
    }

    true
}

#[inline]
fn graph_needs_collapsing(graph: &GraphV1) -> bool {
    graph.row.columns.len() > 1 && !graph_column_has_commit(&graph.row.columns[graph.row.columns.len() - 1])
}

fn graph_collapse(graph: &mut GraphV1) -> bool {
    while graph_needs_collapsing(graph) {
        graph.row.columns.pop();
    }

    true
}

/* C `graph_reorder_parents()` only looks things up (its body is commented out): nothing
 * to port. */

/// C `graph_canvas_append_symbol(graph, symbol)`: the symbol is reduced to what can be
/// seen of it (see the module docs).
#[inline]
fn graph_canvas_append_symbol(core: &mut GraphCore, symbol: Symbol) {
    let rendered = if symbol.has(SYMBOL_COMMIT) {
        GraphSymbol::new_commit(symbol.has(SYMBOL_BOUNDARY), symbol.has(SYMBOL_INITIAL), symbol.has(SYMBOL_MERGE))
    } else {
        GraphSymbol::new(graph_symbol_classify(symbol) as u32, symbol.0 & SYMBOL_COLOR_MASK)
    };

    core.canvas_append_symbol(rendered);
}

fn graph_insert_parents(graph: &mut GraphV1, core: &mut GraphCore, canvas: &mut GraphCanvas) -> bool {
    let size = graph.row.columns.len();
    let orig_size = size;
    let position = graph.position;
    let id = graph.id;
    let parents_size = graph.parents.columns.len();
    let mut branched = false;
    let merge = parents_size > 1;
    /* `canvas->symbols->merge` once the row is done. */
    let mut first_merge = false;
    let mut pos = 0;

    core.canvas_begin(canvas);

    while pos < position {
        let column = &mut graph.row.columns[pos];
        let mut symbol = column.symbol;

        if graph_column_has_commit(column) {
            /* Upstream issue #984: C marks the column as `initial` here when its commit
             * is a parent of the commit being drawn, so every branch point showed up as
             * an initial commit.  Only a commit without parents is initial (see below). */
            symbol.set(SYMBOL_BRANCH, true);
        }
        symbol.set(SYMBOL_VBRANCH, branched);
        if column.id == id {
            branched = true;
            column.id = GraphId::NONE;
        }

        if pos == 0 {
            first_merge = symbol.has(SYMBOL_MERGE);
        }
        graph_canvas_append_symbol(core, symbol);
        pos += 1;
    }

    while pos < position + parents_size {
        let old = graph.row.columns[pos];
        let mut new = graph.parents.columns[pos - position];
        let mut symbol = old.symbol;

        symbol.set(SYMBOL_MERGE, merge);

        if pos == position {
            symbol.set(SYMBOL_COMMIT, true);
            if new.symbol.has(SYMBOL_BOUNDARY) {
                symbol.set(SYMBOL_BOUNDARY, true);
            } else if !graph_column_has_commit(&new) {
                symbol.set(SYMBOL_INITIAL, true);
            }
        } else if old.id == new.id && orig_size == size {
            symbol.set(SYMBOL_VBRANCH, true);
            symbol.set(SYMBOL_BRANCH, true);
            //symbol.merge = 1;
        } else if parents_size > 1 {
            symbol.set(SYMBOL_MERGE, true);
            symbol.set(SYMBOL_VBRANCH, !(pos == position + parents_size - 1));
        } else if graph_column_has_commit(&old) {
            symbol.set(SYMBOL_BRANCH, true);
        }

        if pos == 0 {
            first_merge = symbol.has(SYMBOL_MERGE);
        }
        graph_canvas_append_symbol(core, symbol);
        if !graph_column_has_commit(&old) {
            let color = get_free_graph_color(graph);
            new.symbol.set_color(color);
            graph.parents.columns[pos - position] = new;
        }
        graph.row.columns[pos] = new;
        pos += 1;
    }

    while pos < size {
        let too = graph.row.columns[size - 1].id == id;
        let column = &mut graph.row.columns[pos];
        let mut symbol = column.symbol;

        symbol.set(SYMBOL_VBRANCH, too);
        if column.id.is_some() {
            symbol.set(SYMBOL_BRANCH, true);
            if column.id == id {
                symbol.set(SYMBOL_BRANCHED, true);
                symbol.set(SYMBOL_VBRANCH, too && pos != size - 1);
                column.id = GraphId::NONE;
            }
        }

        if pos == 0 {
            first_merge = symbol.has(SYMBOL_MERGE);
        }
        graph_canvas_append_symbol(core, symbol);
        pos += 1;
    }

    core.canvas_end(canvas, first_merge);

    graph.parents.columns.clear();
    graph.expanded = 0;
    graph.position = 0;

    true
}

pub fn graph_render_parents(graph: &mut GraphV1, core: &mut GraphCore, canvas: &mut GraphCanvas) -> bool {
    if !graph_expand(graph) {
        return false;
    }
    graph_insert_parents(graph, core, canvas);
    if !graph_collapse(graph) {
        return false;
    }

    true
}

/* C `graph_is_merge()` is `GraphCore::canvas_is_merge()`: the merge bit of the row's first
 * symbol is recorded by `canvas_end()`. */

pub fn graph_add_commit(graph: &mut GraphV1, core: &mut GraphCore, _canvas: &mut GraphCanvas, id: &[u8], parents: &[u8], is_boundary: bool) -> bool {
    let mut has_parents = 0;

    if core.ids.len() >= graph.compact_at {
        graph_compact_ids(graph, core);
    }

    /* C keeps the caller's string and `strcmp()`s the column ids with it. */
    let id = cstr(id);
    let id = if id.is_empty() { GraphId::NONE } else { core.ids.intern(id) };

    graph.position = graph_find_column_by_id(&graph.row, id);
    graph.id = id;
    graph.is_boundary = is_boundary;
    graph.has_parents = false;

    let mut parents = cstr(parents);
    while let Some(space) = memchr(parents, b' ') {
        parents = &parents[space + 1..];
        if !graph_add_parent(graph, core, Some(parents)) {
            return false;
        }
        has_parents += 1;
    }

    if graph.parents.columns.is_empty() && !graph_add_parent(graph, core, Some(b"")) {
        return false;
    }

    graph.has_parents = has_parents > 0;

    true
}

/// The glyph class of a symbol that is not the commit: the case it hits in
/// `graph_symbol_to_utf8()` (the finest of the three C functions).
#[inline]
fn graph_symbol_classify(symbol: Symbol) -> u8 {
    if symbol.has(SYMBOL_MERGE) {
        if symbol.has(SYMBOL_BRANCH) {
            return GLYPH_MERGE_BRANCH;
        }
        if symbol.has(SYMBOL_VBRANCH) {
            return GLYPH_MERGE_VBRANCH;
        }
        return GLYPH_MERGE;
    }

    if symbol.has(SYMBOL_BRANCH) {
        if symbol.has(SYMBOL_BRANCHED) {
            if symbol.has(SYMBOL_VBRANCH) {
                return GLYPH_BRANCHED_VBRANCH;
            }
            return GLYPH_BRANCHED;
        }
        if symbol.has(SYMBOL_VBRANCH) {
            return GLYPH_BRANCH_VBRANCH;
        }
        return GLYPH_BRANCH;
    }

    if symbol.has(SYMBOL_VBRANCH) {
        return GLYPH_VBRANCH;
    }

    GLYPH_BLANK
}

static GLYPH_UTF8: [&str; GLYPHS] = ["  ", "━┪", "━┯", "━┑", "─┴", "─┘", "─│", " │", "──"];

static GLYPH_ASCII: [&str; GLYPHS] = ["  ", "-+", "-.", "-.", "-+", "-'", "-|", " |", "--"];

pub fn graph_symbol_to_utf8(symbol: GraphSymbol) -> &'static [u8] {
    if symbol.commit() {
        if symbol.boundary() {
            return " ◯".as_bytes();
        } else if symbol.initial() {
            return " ◎".as_bytes();
        } else if symbol.merge() {
            return " ●".as_bytes();
        }
        return " ∙".as_bytes();
    }

    GLYPH_UTF8[symbol.glyph().min(GLYPHS - 1)].as_bytes()
}

pub fn graph_symbol_to_chtype(symbol: GraphSymbol) -> [chtype; 2] {
    let space = b' ' as chtype;

    if symbol.commit() {
        /* Upstream PR #985: bullet, diamond and '@' instead of 'o', 'M' and 'I'; only
         * boundary commits keep the 'o'. */
        let commit = if symbol.boundary() {
            b'o' as chtype
        } else if symbol.initial() {
            b'@' as chtype
        } else if symbol.merge() {
            crate::curses::ACS_DIAMOND()
        } else {
            crate::curses::ACS_BULLET()
        };
        return [space, commit];
    }

    match symbol.glyph() as u8 {
        GLYPH_MERGE_BRANCH => [ACS_HLINE(), ACS_RTEE()],
        GLYPH_MERGE_VBRANCH | GLYPH_MERGE => [ACS_HLINE(), ACS_URCORNER()],
        GLYPH_BRANCHED_VBRANCH => [ACS_HLINE(), ACS_BTEE()],
        GLYPH_BRANCHED => [ACS_HLINE(), ACS_LRCORNER()],
        GLYPH_BRANCH_VBRANCH => [ACS_HLINE(), ACS_VLINE()],
        GLYPH_BRANCH => [space, ACS_VLINE()],
        GLYPH_VBRANCH => [ACS_HLINE(), ACS_HLINE()],
        _ => [space, space],
    }
}

pub fn graph_symbol_to_ascii(symbol: GraphSymbol) -> &'static [u8] {
    if symbol.commit() {
        if symbol.boundary() {
            return b" o";
        } else if symbol.initial() {
            return b" I";
        } else if symbol.merge() {
            return b" M";
        }
        return b" *";
    }

    GLYPH_ASCII[symbol.glyph().min(GLYPHS - 1)].as_bytes()
}

/* C `graph_foreach_symbol()` is `Graph::foreach_symbol()`. */
