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

//! graph-v2.c — the default graph renderer (`commit-title-graph = v2`).
//!
//! Implementation state for [`crate::graph::Graph`]; the functions below are what the C
//! `struct graph` function pointers pointed to.  They receive the shared [`GraphCore`]
//! (canvas arena + id interner) next to their own state.
//!
//! # How this differs from the C code (the output is identical)
//!
//! This is where the C binary spends >90% of its main view load time, so the port keeps the
//! C structure function by function but changes the cost of each step:
//!
//! * Ids are [`GraphId`] integers.  C compares interned `char *` and hashes the 40 char
//!   string again for every symbol to look up its colour (`colors.id_map`, a libiberty
//!   hash table of `struct id_color`); here the colour map is a byte array indexed by id
//!   (the map is only ever queried by key and counted, never iterated, so the hash table
//!   order has no influence on the result).
//! * `graph_generate_symbols()` in C calls a dozen helpers per column, most of which scan
//!   the row again (`continued_right()`, `flanked()`, `parent_right()`, `shift_left()`,
//!   `new_column()` ...): O(width²) per commit, and rows are 150+ columns wide in big
//!   histories.  Here three linear passes over the rows record, per column, the nearest
//!   column to the left/right holding the same id (using a table indexed by id) and the
//!   other "is there such a column to my left/right" answers; the final pass derives every
//!   flag of the C `struct graph_symbol` from those in O(1).  The straight ports of the C
//!   helpers live in the test module and are compared with the fast path on random
//!   histories.
//! * The symbols are not stored as bit fields: the full C bit field of a symbol
//!   ([`Symbol`]) is mapped to its glyph class (which `graph_symbol_to_*()` case it hits,
//!   memoized in a table indexed by the flags) and appended to the canvas as one byte, see
//!   `graph.rs`.
//! * Ids that no column refers to any more are forgotten (`graph_compact_ids()`).

use crate::curses::{
    chtype, ACS_BTEE, ACS_HLINE, ACS_LRCORNER, ACS_LTEE, ACS_PLUS, ACS_RTEE, ACS_TTEE, ACS_ULCORNER, ACS_URCORNER, ACS_VLINE,
};
use crate::graph::{GraphCanvas, GraphCore, GraphId, GraphSymbol, GRAPH_COLORS};
use crate::string::{cstr, isspace, memchr};
use crate::repo::repo_sizeof_rev;
use crate::util::Global;

/* `struct graph_symbol` of graph-v2.c as bits of a [`Symbol`], in C declaration order.  The
 * colour and the first four flags are where `GraphSymbol` has them. */
pub const SYMBOL_COLOR_MASK: u32 = GraphSymbol::COLOR_MASK;
pub const SYMBOL_COMMIT: u32 = GraphSymbol::COMMIT;
pub const SYMBOL_BOUNDARY: u32 = GraphSymbol::BOUNDARY;
pub const SYMBOL_INITIAL: u32 = GraphSymbol::INITIAL;
pub const SYMBOL_MERGE: u32 = GraphSymbol::MERGE;
pub const SYMBOL_CONTINUED_DOWN: u32 = 1 << 12;
pub const SYMBOL_CONTINUED_UP: u32 = 1 << 13;
pub const SYMBOL_CONTINUED_RIGHT: u32 = 1 << 14;
pub const SYMBOL_CONTINUED_LEFT: u32 = 1 << 15;
pub const SYMBOL_CONTINUED_UP_LEFT: u32 = 1 << 16;
pub const SYMBOL_PARENT_DOWN: u32 = 1 << 17;
pub const SYMBOL_PARENT_RIGHT: u32 = 1 << 18;
pub const SYMBOL_BELOW_COMMIT: u32 = 1 << 19;
pub const SYMBOL_FLANKED: u32 = 1 << 20;
pub const SYMBOL_NEXT_RIGHT: u32 = 1 << 21;
pub const SYMBOL_MATCHES_COMMIT: u32 = 1 << 22;
pub const SYMBOL_SHIFT_LEFT: u32 = 1 << 23;
pub const SYMBOL_CONTINUE_SHIFT: u32 = 1 << 24;
pub const SYMBOL_BELOW_SHIFT: u32 = 1 << 25;
pub const SYMBOL_NEW_COLUMN: u32 = 1 << 26;
pub const SYMBOL_EMPTY: u32 = 1 << 27;

/// `struct graph_symbol` of graph-v2.c: the colour plus the `SYMBOL_*` flags.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Symbol(pub u32);

impl Symbol {
    #[inline]
    pub const fn has(self, bits: u32) -> bool {
        self.0 & bits != 0
    }
    #[inline]
    pub const fn color(self) -> usize {
        (self.0 & SYMBOL_COLOR_MASK) as usize
    }
}

/* Glyph classes: the cases of `graph_symbol_to_utf8()`, in the order they are tested. */
pub const GLYPH_BLANK: u8 = 0;
pub const GLYPH_CROSS_MERGE: u8 = 1;
pub const GLYPH_VERTICAL_MERGE: u8 = 2;
pub const GLYPH_CROSS_OVER: u8 = 3;
pub const GLYPH_VERTICAL_BAR: u8 = 4;
pub const GLYPH_TURN_LEFT: u8 = 5;
pub const GLYPH_MULTI_BRANCH: u8 = 6;
pub const GLYPH_HORIZONTAL_BAR: u8 = 7;
pub const GLYPH_FORKS: u8 = 8;
pub const GLYPH_TURN_DOWN_CROSS_OVER: u8 = 9;
pub const GLYPH_TURN_DOWN: u8 = 10;
pub const GLYPH_MERGE: u8 = 11;
pub const GLYPH_MULTI_MERGE: u8 = 12;
const GLYPHS: usize = 13;

/// `struct graph_column`.
#[derive(Clone, Copy, Debug, Default)]
pub struct GraphColumn {
    pub symbol: Symbol,
    /// Parent SHA1 ID (C: interned `const char *`; `GraphId::NONE` = `NULL`).
    pub id: GraphId,
}

/// `struct graph_row`; `size` is `columns.len()`.
#[derive(Clone, Debug, Default)]
pub struct GraphRow {
    pub columns: Vec<GraphColumn>,
}

/// `struct colors`.
#[derive(Clone, Debug, Default)]
pub struct Colors {
    /// C `htab_t id_map` (id -> colour): indexed by `GraphId::index()`; 0 = no colour
    /// assigned, else colour + 1.
    pub id_map: Vec<u8>,
    pub count: [usize; GRAPH_COLORS],
}

/// Per column results of the passes of `graph_generate_symbols()`.
const AUX_SHIFT_LEFT: u8 = 1 << 0;
const AUX_NEXT_RIGHT: u8 = 1 << 1;
const AUX_PARENT_DOWN: u8 = 1 << 2;
const AUX_PARENT_RIGHT: u8 = 1 << 3;
const AUX_CONTINUED_UP_LEFT: u8 = 1 << 4;

/// "No such column" in `Scratch::left`/`right`.
const NO_COLUMN: u32 = u32::MAX;

/// Work buffers of `graph_generate_symbols()`, reused for every row.
#[derive(Clone, Debug, Default)]
struct Scratch {
    /// Indexed by `GraphId.0`: `stamp << 32 | column` of the column last seen holding that
    /// id in the pass identified by `stamp`.
    table: Vec<u64>,
    stamp: u32,
    /// Nearest column to the left/right holding the same id in `row`.
    left: Vec<u32>,
    right: Vec<u32>,
    /// `AUX_*` bits; one element longer than the row.
    aux: Vec<u8>,
    sparse: SparseScratch,
}

/// Work buffers of `graph_generate_symbols_sparse()`.
#[derive(Clone, Debug, Default)]
struct SparseScratch {
    /// The ids of the three rows, without the symbols between them, so that searching them
    /// is fast.
    row: Vec<GraphId>,
    prev_row: Vec<GraphId>,
    next_row: Vec<GraphId>,
    /// The packed symbols of the row.
    packed: Vec<u8>,
    /// Columns that need the full classification.
    busy: Vec<u32>,
    /// Columns that are shifted left.
    shifted: Vec<u32>,
}

impl Scratch {
    /// A stamp no table entry carries yet.
    #[inline]
    fn next_stamp(&mut self) -> u32 {
        if self.stamp == u32::MAX {
            self.table.iter_mut().for_each(|entry| *entry = 0);
            self.stamp = 0;
        }
        self.stamp += 1;
        self.stamp
    }
}

/// The interner is compacted when it holds this many ids (at least).
const COMPACT_MIN: usize = 4096;

/// `struct graph_v2`.
#[derive(Clone, Debug)]
pub struct GraphV2 {
    pub row: GraphRow,
    pub parents: GraphRow,
    pub prev_row: GraphRow,
    pub next_row: GraphRow,
    pub position: usize,
    pub prev_position: usize,
    pub id: GraphId,
    pub colors: Colors,
    pub has_parents: bool,
    pub is_boundary: bool,
    /// The interned empty string: the colour key of columns without id (C: `""`).
    empty_id: GraphId,
    /// Compact the interner when it has grown to this many ids.
    compact_at: usize,
    scratch: Scratch,
}

impl Default for GraphV2 {
    fn default() -> GraphV2 {
        GraphV2 {
            row: GraphRow::default(),
            parents: GraphRow::default(),
            prev_row: GraphRow::default(),
            next_row: GraphRow::default(),
            position: 0,
            prev_position: 0,
            id: GraphId::NONE,
            colors: Colors::default(),
            has_parents: false,
            is_boundary: false,
            empty_id: GraphId::NONE,
            compact_at: COMPACT_MIN,
            scratch: Scratch::default(),
        }
    }
}

/// C `init_graph_v2()` (the state only; `graph::init_graph` wraps it).
pub fn init_graph_v2() -> GraphV2 {
    GraphV2::default()
}

/*
 * Ids and colours.
 *
 * C: `intern_string()` (-> `GraphIds::intern`) and the `id_color` hash table
 * (`id_color_new()`, `id_color_delete()`, `id_color_eq()`, `key_del()`, `id_color_hash()`
 * have no counterpart: the table is `Colors::id_map`).
 */

/// C `intern_string(str)`.
#[inline]
fn intern_string(core: &mut GraphCore, str: Option<&[u8]>) -> GraphId {
    core.ids.intern_opt(str)
}

#[inline]
fn colors_add_id(colors: &mut Colors, id: GraphId, color: usize) {
    let slot = &mut colors.id_map[id.index()];

    if *slot == 0 {
        *slot = color as u8 + 1;
        colors.count[color] += 1;
    }
}

#[inline]
fn colors_remove_id(colors: &mut Colors, id: GraphId) {
    if let Some(slot) = id.is_some().then(|| colors.id_map.get_mut(id.index())).flatten() {
        if *slot != 0 {
            colors.count[*slot as usize - 1] -= 1;
            *slot = 0;
        }
    }
}

/// C `colors_get_color()`: `usize::MAX` when the id has no colour.
#[inline]
fn colors_get_color(colors: &Colors, id: GraphId) -> usize {
    (colors.id_map[id.index()] as usize).wrapping_sub(1)
}

#[inline]
fn colors_get_free_color(colors: &Colors) -> usize {
    let mut free_color = 0;
    let mut lowest = usize::MAX;

    for (i, &count) in colors.count.iter().enumerate() {
        if count < lowest {
            lowest = count;
            free_color = i;
        }
    }
    free_color
}

/// C `colors_init()`: make the map cover all ids.
#[inline]
fn colors_init(colors: &mut Colors, core: &GraphCore) {
    if colors.id_map.len() < core.ids.len() {
        colors.id_map.resize(core.ids.len(), 0);
    }
}

/// C `get_color(graph, new_id)`.  `new_id` must not be `NONE`: the caller passes the
/// interned `""` for C's `NULL` (see `graph_generate_symbols()`).
#[inline]
fn get_color(colors: &mut Colors, new_id: GraphId) -> usize {
    let color = colors_get_color(colors, new_id);

    if color < usize::MAX {
        return color;
    }

    let color = colors_get_free_color(colors);
    colors_add_id(colors, new_id, color);

    color
}

/// Forget the ids no column refers to and renumber the rest (see `GraphIds::compact`).
#[cold]
fn graph_compact_ids(graph: &mut GraphV2, core: &mut GraphCore) {
    let GraphV2 { row, parents, prev_row, next_row, id, colors, empty_id, scratch, .. } = graph;
    let rows = [row, parents, prev_row, next_row];

    let live = rows.iter().flat_map(|row| row.columns.iter().map(|column| column.id));
    let colored = colors.id_map.iter().enumerate().filter(|(_, &color)| color != 0).map(|(index, _)| GraphId(index as u32 + 1));
    let remap = core.ids.compact(live.chain(colored).chain([*id, *empty_id]));

    for row in rows {
        for column in &mut row.columns {
            column.id = GraphId(remap[column.id.0 as usize]);
        }
    }
    *id = GraphId(remap[id.0 as usize]);
    *empty_id = GraphId(remap[empty_id.0 as usize]);

    let mut id_map = vec![0u8; core.ids.len()];
    for (index, &color) in colors.id_map.iter().enumerate() {
        if color != 0 {
            id_map[remap[index + 1] as usize - 1] = color;
        }
    }
    colors.id_map = id_map;

    /* Entries of old passes never match a new stamp, but the table can shrink. */
    scratch.table = Vec::new();

    graph.compact_at = COMPACT_MIN.max(core.ids.len() * 4);
}

pub fn done_graph_rendering(graph: &mut GraphV2, core: &mut GraphCore) {
    /* C frees the rows and leaves the graph unusable for further commits; here it is as
     * good as new (minus the canvases, which stay valid). */
    *graph = GraphV2::default();
    core.ids.clear();
}

/* C `done_graph()` is `Graph::done()`: dropping the graph frees the colour map and the
 * interned ids. */

#[inline]
fn graph_column_has_commit(col: &GraphColumn) -> bool {
    col.id.is_some()
}

fn graph_find_column_by_id(row: &GraphRow, id: GraphId) -> usize {
    let mut free_column = row.columns.len();

    for (i, column) in row.columns.iter().enumerate() {
        if !graph_column_has_commit(column) && free_column == row.columns.len() {
            free_column = i;
        } else if column.id == id {
            return i;
        }
    }

    free_column
}

fn graph_find_free_column(row: &GraphRow) -> usize {
    row.columns.iter().position(|column| !graph_column_has_commit(column)).unwrap_or(row.columns.len())
}

/// C `graph_insert_column(graph, row, pos, id)`; `id` is already interned and
/// `is_boundary` is `graph->is_boundary`.
#[inline]
fn graph_insert_column(is_boundary: bool, row: &mut GraphRow, pos: usize, id: GraphId) {
    let symbol = Symbol(if is_boundary { SYMBOL_BOUNDARY } else { 0 });

    row.columns.insert(pos, GraphColumn { symbol, id });
}

pub fn graph_add_parent(graph: &mut GraphV2, core: &mut GraphCore, parent: Option<&[u8]>) -> bool {
    if graph.has_parents {
        return true;
    }
    let parent = intern_string(core, parent.map(cstr));
    let pos = graph.parents.columns.len();
    graph_insert_column(graph.is_boundary, &mut graph.parents, pos, parent);
    true
}

#[inline]
fn graph_needs_expansion(graph: &GraphV2) -> bool {
    graph.position + graph.parents.columns.len() > graph.row.columns.len()
}

fn graph_expand(graph: &mut GraphV2) -> bool {
    while graph_needs_expansion(graph) {
        let is_boundary = graph.is_boundary;
        let (prev_size, size, next_size) = (graph.prev_row.columns.len(), graph.row.columns.len(), graph.next_row.columns.len());

        graph_insert_column(is_boundary, &mut graph.prev_row, prev_size, GraphId::NONE);
        graph_insert_column(is_boundary, &mut graph.row, size, GraphId::NONE);
        graph_insert_column(is_boundary, &mut graph.next_row, next_size, GraphId::NONE);
    }

    true
}

#[inline]
fn graph_needs_collapsing(graph: &GraphV2) -> bool {
    graph.row.columns.len() > 1 && !graph_column_has_commit(&graph.row.columns[graph.row.columns.len() - 1])
}

fn graph_collapse(graph: &mut GraphV2) -> bool {
    while graph_needs_collapsing(graph) {
        graph.prev_row.columns.pop();
        graph.row.columns.pop();
        graph.next_row.columns.pop();
    }

    true
}

/// The symbol reduced to what can be seen of it (see the module docs).
#[inline]
fn graph_rendered_symbol(symbol: Symbol) -> GraphSymbol {
    if symbol.has(SYMBOL_COMMIT) {
        GraphSymbol::new_commit(symbol.has(SYMBOL_BOUNDARY), symbol.has(SYMBOL_INITIAL), symbol.has(SYMBOL_MERGE))
    } else {
        GraphSymbol::new(graph_symbol_glyph(symbol) as u32, symbol.0 & SYMBOL_COLOR_MASK)
    }
}

/// C `graph_canvas_append_symbol(graph, canvas, symbol)`.
#[inline]
fn graph_canvas_append_symbol(core: &mut GraphCore, symbol: Symbol) {
    core.canvas_append_symbol(graph_rendered_symbol(symbol));
}

fn graph_row_clear_commit(row: &mut GraphRow, id: GraphId) {
    for column in &mut row.columns {
        if column.id == id {
            column.id = GraphId::NONE;
        }
    }
}

fn graph_insert_parents(graph: &mut GraphV2) {
    let is_boundary = graph.is_boundary;
    /* C calls graph_find_free_column(next_row) for every parent.  Columns are only ever
     * filled in this loop, so the search can continue where the last one stopped. */
    let mut free_column = 0;

    for i in 0..graph.parents.columns.len() {
        let new = graph.parents.columns[i];

        if graph_column_has_commit(&new) {
            let next_row = &mut graph.next_row;
            let size = next_row.columns.len();

            while free_column < size && graph_column_has_commit(&next_row.columns[free_column]) {
                free_column += 1;
            }
            let match_ = free_column;

            if match_ == size && (size == 0 || graph_column_has_commit(&next_row.columns[size - 1])) {
                graph_insert_column(is_boundary, next_row, size, new.id);
                let size = graph.row.columns.len();
                graph_insert_column(is_boundary, &mut graph.row, size, GraphId::NONE);
                let size = graph.prev_row.columns.len();
                graph_insert_column(is_boundary, &mut graph.prev_row, size, GraphId::NONE);
            } else {
                next_row.columns[match_] = new;
            }
        }
    }
}

fn commit_is_in_row(id: GraphId, row: &GraphRow) -> bool {
    row.columns.iter().any(|column| graph_column_has_commit(column) && id == column.id)
}

fn graph_remove_collapsed_columns(graph: &mut GraphV2) {
    let GraphV2 { next_row: row, prev_row, parents, position, id, .. } = graph;
    let size = row.columns.len();
    let row = &mut row.columns[..size];
    let prev_row = &prev_row.columns[..size];

    for i in (1..size).rev() {
        if i == *position {
            continue;
        }

        if i == *position + 1 {
            continue;
        }

        if row[i].id == *id {
            continue;
        }

        if row[i].id != row[i - 1].id {
            continue;
        }

        if commit_is_in_row(row[i].id, parents) && !graph_column_has_commit(&prev_row[i]) {
            continue;
        }

        if row[i - 1].id != prev_row[i - 1].id || prev_row[i - 1].symbol.has(SYMBOL_SHIFT_LEFT) {
            if i + 1 >= size {
                row[i] = GraphColumn::default();
            } else {
                row[i] = row[i + 1];
            }
        }
    }
}

fn graph_fill_empty_columns(graph: &mut GraphV2) {
    let row = &mut graph.next_row.columns[..];

    for i in (0..row.len().saturating_sub(1)).rev() {
        if !graph_column_has_commit(&row[i]) {
            row[i] = row[i + 1];
        }
    }
}

fn graph_generate_next_row(graph: &mut GraphV2) {
    graph_row_clear_commit(&mut graph.next_row, graph.id);
    graph_insert_parents(graph);
    graph_remove_collapsed_columns(graph);
    graph_fill_empty_columns(graph);
}

fn commits_in_row(row: &GraphRow) -> usize {
    row.columns.iter().filter(|column| graph_column_has_commit(column)).count()
}

fn graph_commit_next_row(graph: &mut GraphV2) {
    let has_parents = commits_in_row(&graph.parents) > 0;
    let size = graph.row.columns.len();
    let position = graph.position;
    let row = &mut graph.row.columns[..size];
    let prev_row = &mut graph.prev_row.columns[..size];
    let next_row = &graph.next_row.columns[..size];

    for i in 0..size {
        let mut prev = row[i];

        if i == position && has_parents {
            prev = next_row[i];
        }

        if !graph_column_has_commit(&prev) {
            prev = next_row[i];
        }

        prev_row[i] = prev;
        row[i] = next_row[i];
    }

    graph.prev_position = graph.position;
}

#[inline]
fn continued_down(row: &[GraphColumn], next_row: &[GraphColumn], pos: usize) -> bool {
    if row[pos].id != next_row[pos].id {
        return false;
    }

    if row[pos].symbol.has(SYMBOL_SHIFT_LEFT) {
        return false;
    }

    true
}

/* The C helpers shift_left(), new_column(), continued_right(), continued_left(),
 * parent_down(), parent_right(), flanked() and below_commit() each rescan the rows for
 * one column.  graph_generate_symbols() computes their results for all columns at once;
 * their straight ports are in the test module (`reference`), where they are checked
 * against it. */

fn graph_generate_symbols(graph: &mut GraphV2, core: &mut GraphCore, canvas: &mut GraphCanvas) {
    if graph.row.columns.len() < SPARSE_MIN_WIDTH || !graph_generate_symbols_sparse(graph, core, canvas) {
        graph_generate_symbols_dense(graph, core, canvas);
    }
}

/// Narrower rows are not worth the set-up of `graph_generate_symbols_sparse()`.
const SPARSE_MIN_WIDTH: usize = 16;
/// With more busy columns than this, searching the rows for each of them is slower than the
/// linear passes of `graph_generate_symbols_dense()`.
const SPARSE_MAX_BUSY: usize = 48;

fn contains_id(ids: &[GraphId], id: GraphId) -> bool {
    let mut chunks = ids.chunks_exact(16);

    /* Without a branch per id the compiler can compare several at once. */
    chunks.by_ref().any(|chunk| chunk.iter().fold(false, |found, &other| found | (other == id))) || chunks.remainder().contains(&id)
}

fn find_id(ids: &[GraphId], id: GraphId) -> Option<usize> {
    let skipped = ids.chunks_exact(16).take_while(|chunk| !chunk.iter().fold(false, |found, &other| found | (other == id))).count() * 16;

    ids[skipped..].iter().position(|&other| other == id).map(|index| skipped + index)
}

/// `graph_generate_symbols_dense()` for wide rows in which few columns change, as is typical:
/// in the Linux kernel's history 7 of 314.  Returns false, with nothing changed, if the row
/// is not of that kind.
///
/// A column is idle if it holds the same id in all three rows, was not shifted left in the
/// previous row and is not in this one, and holds neither the commit nor, in a merge, a
/// parent.  Such a symbol is continued up and down, so it is a vertical bar unless it is
/// flanked or, in a merge, has a parent to the right: then it is a cross over
/// (`idle_columns_are_bars_or_cross_overs` checks this for all flags).  Either holds for a
/// contiguous range of columns next to the commit.  Only the other, busy columns need all
/// their flags.
fn graph_generate_symbols_sparse(graph: &mut GraphV2, core: &mut GraphCore, canvas: &mut GraphCanvas) -> bool {
    let commits = commits_in_row(&graph.parents);
    let merge = commits > 1;

    colors_init(&mut graph.colors, core);

    let GraphV2 { row, parents, prev_row, next_row, position, prev_position, id, colors, empty_id, scratch, .. } = graph;
    let (position, prev_position, id, empty_id) = (*position, *prev_position, *id, *empty_id);
    let size = row.columns.len();
    let row_columns = &mut row.columns[..size];
    let prev_columns = &prev_row.columns[..size];
    let next_columns = &next_row.columns[..size];
    let SparseScratch { row, prev_row, next_row, packed, busy, shifted } = &mut scratch.sparse;

    if empty_id.is_none() {
        return false;
    }

    row.clear();
    row.extend(row_columns.iter().map(|column| column.id));
    prev_row.clear();
    prev_row.extend(prev_columns.iter().map(|column| column.id));
    next_row.clear();
    next_row.extend(next_columns.iter().map(|column| column.id));

    busy.clear();
    shifted.clear();
    for (pos, &column_id) in row.iter().enumerate() {
        let below_shift = prev_columns[pos].symbol.has(SYMBOL_SHIFT_LEFT);
        let continued_up = prev_row[pos] == column_id && !below_shift;

        if !continued_up || next_row[pos] != column_id || column_id.is_none() || column_id == id || pos == position {
            if busy.len() == SPARSE_MAX_BUSY {
                return false;
            }
            busy.push(pos as u32);
            /* shift_left(): the next column with this id is shifted towards this one. */
            if !continued_up && column_id.is_some() {
                if let Some(distance) = find_id(&row[pos + 1..], column_id) {
                    shifted.push((pos + 1 + distance) as u32);
                }
            }
        }
    }
    busy.extend_from_slice(shifted);
    if merge {
        for parent in parents.columns.iter().filter(|column| graph_column_has_commit(column)) {
            let mut start = 0;
            while let Some(distance) = find_id(&next_row[start..], parent.id) {
                busy.push((start + distance) as u32);
                start += distance + 1;
            }
        }
    }
    busy.sort_unstable();
    busy.dedup();

    /* An id without a colour gets one in the order of the columns. */
    packed.clear();
    packed.extend(row.iter().map(|&column_id| if column_id.is_some() { colors.id_map[column_id.index()] } else { 0 }));
    let mut next_busy = busy.iter().peekable();
    if packed.contains(&0) {
        for (pos, &color) in packed.iter().enumerate() {
            let is_busy = next_busy.next_if(|&&busy| busy as usize == pos).is_some();
            if color == 0 && !is_busy {
                return false;
            }
        }
    }

    let is_new_parent = |pos: usize| next_row[pos] != row[pos] && next_row[pos].is_some() && commit_is_in_row(next_row[pos], parents);
    let busy_columns = || busy.iter().map(|&pos| pos as usize);
    let first_commit_column = busy_columns().find(|&pos| row[pos] == id).unwrap_or(usize::MAX);
    let last_commit_column = busy_columns().rev().find(|&pos| row[pos] == id).unwrap_or(0);
    let last_new_parent = busy_columns().rev().find(|&pos| is_new_parent(pos)).unwrap_or(0);

    let idle_symbol = |glyph: u8| GraphSymbol::new(glyph as u32, 0).pack();
    let cross_over_start = first_commit_column.saturating_add(1).min(position);
    let cross_over_end = last_commit_column.max(if merge { last_new_parent } else { 0 }).max(position);
    let bar = idle_symbol(GLYPH_VERTICAL_BAR).wrapping_sub(1);
    let cross_over = idle_symbol(GLYPH_CROSS_OVER).wrapping_sub(1);
    packed[..cross_over_start].iter_mut().for_each(|color| *color = color.wrapping_add(bar));
    packed[cross_over_start..cross_over_end].iter_mut().for_each(|color| *color = color.wrapping_add(cross_over));
    packed[cross_over_end..].iter_mut().for_each(|color| *color = color.wrapping_add(bar));

    /* Later rows only ask whether a column was shifted left. */
    for column in row_columns.iter_mut() {
        column.symbol = Symbol::default();
    }

    let row_flags = if commits < 1 { SYMBOL_INITIAL } else { 0 } | if merge { SYMBOL_MERGE } else { 0 };
    let is_shifted = |pos: usize| shifted.contains(&(pos as u32));

    for pos in busy_columns() {
        let (column_id, prev_id, next_id) = (row[pos], prev_row[pos], next_row[pos]);
        let below_shift = prev_columns[pos].symbol.has(SYMBOL_SHIFT_LEFT);
        let (start, end) = if pos < position { (0, position) } else { (position, size) };
        let flag = |bit: u32, value: bool| if value { bit } else { 0 };

        let mut symbol = row_flags
            | flag(SYMBOL_COMMIT, pos == position)
            | flag(SYMBOL_BOUNDARY, pos == position && next_columns[pos].symbol.has(SYMBOL_BOUNDARY))
            | flag(SYMBOL_CONTINUED_DOWN, column_id == next_id)
            | flag(SYMBOL_CONTINUED_UP, prev_id == column_id && !below_shift)
            | flag(SYMBOL_CONTINUED_RIGHT, contains_id(&row[pos + 1..end.max(pos + 1)], column_id))
            | flag(SYMBOL_CONTINUED_LEFT, column_id.is_some() && contains_id(&row[start..pos], column_id))
            | flag(SYMBOL_CONTINUED_UP_LEFT, prev_id.is_some() && contains_id(&prev_row[..pos], prev_id))
            | flag(SYMBOL_PARENT_DOWN, commit_is_in_row(next_id, parents))
            | flag(SYMBOL_PARENT_RIGHT, pos > position && pos < last_new_parent)
            | flag(SYMBOL_BELOW_COMMIT, pos == prev_position && column_id == prev_id)
            | flag(SYMBOL_FLANKED, if pos < position { first_commit_column < pos } else { last_commit_column > pos })
            | flag(SYMBOL_NEXT_RIGHT, contains_id(&next_row[pos + 1..], next_id))
            | flag(SYMBOL_MATCHES_COMMIT, column_id == id)
            | flag(SYMBOL_SHIFT_LEFT, is_shifted(pos))
            | flag(SYMBOL_CONTINUE_SHIFT, is_shifted(pos + 1))
            | flag(SYMBOL_BELOW_SHIFT, below_shift)
            | flag(SYMBOL_NEW_COLUMN, prev_id.is_none() || !contains_id(&prev_row[pos..], column_id))
            | flag(SYMBOL_EMPTY, column_id.is_none());

        let color_id = [column_id, next_id].into_iter().find(|id| id.is_some()).unwrap_or(empty_id);
        symbol |= get_color(colors, color_id) as u32;

        row_columns[pos].symbol = Symbol(symbol);
        packed[pos] = graph_rendered_symbol(Symbol(symbol)).pack();
    }

    core.canvas_begin(canvas);
    core.canvas_append_packed(packed);
    core.canvas_end(canvas, merge);

    colors_remove_id(colors, id);
    true
}

fn graph_generate_symbols_dense(graph: &mut GraphV2, core: &mut GraphCore, canvas: &mut GraphCanvas) {
    let commits = commits_in_row(&graph.parents);
    let initial = commits < 1;
    let merge = commits > 1;

    colors_init(&mut graph.colors, core);
    if graph.empty_id.is_none() {
        /* The colour of a column without id is the colour of the id "". */
        graph.empty_id = core.ids.intern(b"");
        colors_init(&mut graph.colors, core);
    }

    let GraphV2 { row, parents, prev_row, next_row, position, prev_position, id, colors, empty_id, scratch, .. } = graph;
    let (position, prev_position, id, empty_id) = (*position, *prev_position, *id, *empty_id);
    let size = row.columns.len();
    let row = &mut row.columns[..size];
    let prev_row = &prev_row.columns[..size];
    let next_row = &next_row.columns[..size];

    /* The parents, for parent_down() and parent_right(); usually one or two. */
    let mut parent_ids = [GraphId::NONE; 2];
    let mut many_parents = false;
    for (i, parent) in parents.columns.iter().filter(|column| graph_column_has_commit(column)).enumerate() {
        if i < parent_ids.len() {
            parent_ids[i] = parent.id;
        } else {
            many_parents = true;
        }
    }
    let is_parent = |id: GraphId| -> bool {
        id.is_some() && (id == parent_ids[0] || id == parent_ids[1] || (many_parents && commit_is_in_row(id, parents)))
    };

    if scratch.table.len() <= core.ids.len() {
        scratch.table.resize(core.ids.len() + 1, 0);
    }
    scratch.left.resize(size, NO_COLUMN);
    scratch.right.resize(size, NO_COLUMN);
    scratch.aux.resize(size + 1, 0);
    scratch.aux[size] = 0;

    /* Pass 1, over the row from the left: the nearest column to the left and to the right
     * with the same id, shift_left(), and the first and last column of the commit (for
     * flanked()). */
    let stamp = scratch.next_stamp();
    let Scratch { table, left, right, aux, stamp: scratch_stamp_field, .. } = &mut *scratch;
    let table = &mut table[..];
    let left = &mut left[..size];
    let right = &mut right[..size];
    let aux = &mut aux[..size + 1];
    let key = (stamp as u64) << 32;
    let mut first_commit_column = usize::MAX;
    let mut last_commit_column = 0;

    for pos in 0..size {
        let column_id = row[pos].id;
        let entry = &mut table[column_id.0 as usize];
        let mut bits = 0;

        if (*entry >> 32) as u32 == stamp {
            let nearest = *entry as u32;

            left[pos] = nearest;
            right[nearest as usize] = pos as u32;
            /* shift_left(row, prev_row, pos): the nearest column to the left with the same
             * id is not continued down from the previous row. */
            if graph_column_has_commit(&row[pos]) && !continued_down(prev_row, row, nearest as usize) {
                bits |= AUX_SHIFT_LEFT;
            }
        } else {
            left[pos] = NO_COLUMN;
        }
        right[pos] = NO_COLUMN;
        *entry = key | pos as u64;
        aux[pos] = bits;

        if column_id == id {
            if first_commit_column == usize::MAX {
                first_commit_column = pos;
            }
            last_commit_column = pos;
        }
    }

    /* Pass 2, over the next row from the right: next_right (continued_right(next_row, pos,
     * 0)), parent_down() and parent_right() (a parent that is not in the same column of
     * the row somewhere to the right). */
    let stamp = scratch_stamp(table, scratch_stamp_field);
    let key = (stamp as u64) << 32;
    let mut parent_to_the_right = false;

    for pos in (0..size).rev() {
        let column_id = next_row[pos].id;
        let entry = &mut table[column_id.0 as usize];
        let mut bits = aux[pos];

        if parent_to_the_right {
            bits |= AUX_PARENT_RIGHT;
        }
        if (*entry >> 32) as u32 == stamp {
            bits |= AUX_NEXT_RIGHT;
        } else {
            *entry = key;
        }
        if is_parent(column_id) {
            bits |= AUX_PARENT_DOWN;
            if column_id != row[pos].id {
                parent_to_the_right = true;
            }
        }
        aux[pos] = bits;
    }

    /* Pass 3, over the previous row from the left: continued_up_left
     * (continued_left(prev_row, pos, prev_row->size)).  Afterwards the table holds the last
     * column of every id of the previous row, which answers new_column() below. */
    let stamp = scratch_stamp(table, scratch_stamp_field);
    let key = (stamp as u64) << 32;

    for pos in 0..size {
        let column_id = prev_row[pos].id;
        let entry = &mut table[column_id.0 as usize];

        if column_id.is_some() && (*entry >> 32) as u32 == stamp {
            aux[pos] |= AUX_CONTINUED_UP_LEFT;
        }
        *entry = key | pos as u64;
    }

    core.canvas_begin(canvas);

    let row_flags = if initial { SYMBOL_INITIAL } else { 0 } | if merge { SYMBOL_MERGE } else { 0 };

    for pos in 0..size {
        let column_id = row[pos].id;
        let next_id = next_row[pos].id;
        let prev = prev_row[pos];
        let bits = aux[pos];
        let below_shift = prev.symbol.has(SYMBOL_SHIFT_LEFT);
        let (start, end) = if pos < position { (0, position) } else { (position, size) };
        let mut symbol = row_flags;

        if pos == position {
            symbol |= SYMBOL_COMMIT;
            if next_row[pos].symbol.has(SYMBOL_BOUNDARY) {
                symbol |= SYMBOL_BOUNDARY;
            }
        }

        /* continued_down(row, next_row, pos); the row's own shift_left is never set at
         * this point (the column was copied from the next row or is new). */
        if column_id == next_id {
            symbol |= SYMBOL_CONTINUED_DOWN;
        }
        /* continued_down(prev_row, row, pos) */
        if prev.id == column_id && !below_shift {
            symbol |= SYMBOL_CONTINUED_UP;
        }
        /* continued_right(row, pos, graph->position) */
        if (right[pos] as usize) < end {
            symbol |= SYMBOL_CONTINUED_RIGHT;
        }
        /* continued_left(row, pos, graph->position) */
        if column_id.is_some() && left[pos] != NO_COLUMN && left[pos] as usize >= start {
            symbol |= SYMBOL_CONTINUED_LEFT;
        }
        if bits & AUX_CONTINUED_UP_LEFT != 0 {
            symbol |= SYMBOL_CONTINUED_UP_LEFT;
        }

        if bits & AUX_PARENT_DOWN != 0 {
            symbol |= SYMBOL_PARENT_DOWN;
        }
        if pos > position && bits & AUX_PARENT_RIGHT != 0 {
            symbol |= SYMBOL_PARENT_RIGHT;
        }

        /* below_commit(pos, graph) */
        if pos == prev_position && column_id == prev.id {
            symbol |= SYMBOL_BELOW_COMMIT;
        }
        /* flanked(row, pos, graph->position, graph->id) */
        if if pos < position { first_commit_column < pos } else { last_commit_column > pos } {
            symbol |= SYMBOL_FLANKED;
        }
        if bits & AUX_NEXT_RIGHT != 0 {
            symbol |= SYMBOL_NEXT_RIGHT;
        }
        if column_id == id {
            symbol |= SYMBOL_MATCHES_COMMIT;
        }

        if bits & AUX_SHIFT_LEFT != 0 {
            symbol |= SYMBOL_SHIFT_LEFT;
        }
        if aux[pos + 1] & AUX_SHIFT_LEFT != 0 {
            symbol |= SYMBOL_CONTINUE_SHIFT;
        }
        if below_shift {
            symbol |= SYMBOL_BELOW_SHIFT;
        }

        /* new_column(row, prev_row, pos): the previous row has no id in this column or
         * does not have this column's id here or further right. */
        let entry = table[column_id.0 as usize];
        if !graph_column_has_commit(&prev) || !((entry >> 32) as u32 == stamp && entry as u32 as usize >= pos) {
            symbol |= SYMBOL_NEW_COLUMN;
        }
        if !graph_column_has_commit(&row[pos]) {
            symbol |= SYMBOL_EMPTY;
        }

        let color_id = if column_id.is_some() {
            column_id
        } else if next_id.is_some() {
            next_id
        } else {
            empty_id
        };
        symbol |= get_color(colors, color_id) as u32;

        row[pos].symbol = Symbol(symbol);
        graph_canvas_append_symbol(core, Symbol(symbol));
    }

    core.canvas_end(canvas, merge);

    colors_remove_id(colors, id);
}

/// `Scratch::next_stamp()` for a table that is already borrowed.
#[inline]
fn scratch_stamp(table: &mut [u64], stamp: &mut u32) -> u32 {
    if *stamp == u32::MAX {
        table.iter_mut().for_each(|entry| *entry = 0);
        *stamp = 0;
    }
    *stamp += 1;
    *stamp
}

pub fn graph_render_parents(graph: &mut GraphV2, core: &mut GraphCore, canvas: &mut GraphCanvas) -> bool {
    if graph.parents.columns.is_empty() && !graph_add_parent(graph, core, None) {
        return false;
    }

    if !graph_expand(graph) {
        return false;
    }

    graph_generate_next_row(graph);
    graph_generate_symbols(graph, core, canvas);
    graph_commit_next_row(graph);

    graph.parents.columns.clear();
    graph.position = 0;

    if !graph_collapse(graph) {
        return false;
    }

    true
}

/* C `graph_is_merge()` is `GraphCore::canvas_is_merge()`: the merge bit of the row's first
 * symbol is recorded by `canvas_end()`. */

pub fn graph_add_commit(graph: &mut GraphV2, core: &mut GraphCore, canvas: &mut GraphCanvas, id: &[u8], parents: &[u8], is_boundary: bool) -> bool {
    let mut has_parents = 0;

    if core.ids.len() >= graph.compact_at {
        graph_compact_ids(graph, core);
    }

    let id = core.ids.intern(cstr(id));

    graph.position = graph_find_column_by_id(&graph.row, id);
    graph.id = id;
    graph.is_boundary = is_boundary;
    graph.has_parents = false;

    let mut parents = cstr(parents);
    let max = repo_sizeof_rev() - 1;
    while let Some(space) = memchr(parents, b' ') {
        parents = &parents[space + 1..];
        /* char parent[SIZEOF_REV] = {0}; string_copy_rev(parent, parents); */
        let length = parents.iter().take(max).position(|&c| isspace(c)).unwrap_or(parents.len().min(max));
        let parent = &parents[..length];

        if !graph_add_parent(graph, core, if parent.is_empty() { None } else { Some(parent) }) {
            return false;
        }
        has_parents += 1;
    }

    graph.has_parents = has_parents > 0;

    true
}

/*
 * Symbol classification.
 */

fn graph_symbol_forks(symbol: Symbol) -> bool {
    if !symbol.has(SYMBOL_CONTINUED_DOWN) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_RIGHT) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_UP) {
        return false;
    }

    true
}

fn graph_symbol_cross_merge(symbol: Symbol) -> bool {
    if symbol.has(SYMBOL_EMPTY) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_UP) && !symbol.has(SYMBOL_NEW_COLUMN) && !symbol.has(SYMBOL_BELOW_COMMIT) {
        return false;
    }

    if symbol.has(SYMBOL_SHIFT_LEFT) && symbol.has(SYMBOL_CONTINUED_UP_LEFT) {
        return false;
    }

    if symbol.has(SYMBOL_NEXT_RIGHT) {
        return false;
    }

    if symbol.has(SYMBOL_MERGE)
        && symbol.has(SYMBOL_CONTINUED_UP)
        && symbol.has(SYMBOL_CONTINUED_RIGHT)
        && symbol.has(SYMBOL_CONTINUED_LEFT)
        && symbol.has(SYMBOL_PARENT_DOWN)
        && !symbol.has(SYMBOL_NEXT_RIGHT)
    {
        return true;
    }

    false
}

fn graph_symbol_vertical_merge(symbol: Symbol) -> bool {
    if symbol.has(SYMBOL_EMPTY) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_UP) && !symbol.has(SYMBOL_NEW_COLUMN) && !symbol.has(SYMBOL_BELOW_COMMIT) {
        return false;
    }

    if symbol.has(SYMBOL_SHIFT_LEFT) && symbol.has(SYMBOL_CONTINUED_UP_LEFT) {
        return false;
    }

    if symbol.has(SYMBOL_NEXT_RIGHT) {
        return false;
    }

    if !symbol.has(SYMBOL_MATCHES_COMMIT) {
        return false;
    }

    if symbol.has(SYMBOL_MERGE)
        && symbol.has(SYMBOL_CONTINUED_UP)
        && symbol.has(SYMBOL_CONTINUED_LEFT)
        && symbol.has(SYMBOL_PARENT_DOWN)
        && !symbol.has(SYMBOL_CONTINUED_RIGHT)
    {
        return true;
    }

    false
}

fn graph_symbol_cross_over(symbol: Symbol) -> bool {
    if symbol.has(SYMBOL_EMPTY) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_DOWN) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_UP) && !symbol.has(SYMBOL_NEW_COLUMN) && !symbol.has(SYMBOL_BELOW_COMMIT) {
        return false;
    }

    if symbol.has(SYMBOL_SHIFT_LEFT) {
        return false;
    }

    if symbol.has(SYMBOL_PARENT_RIGHT) && symbol.has(SYMBOL_MERGE) {
        return true;
    }

    if symbol.has(SYMBOL_FLANKED) {
        return true;
    }

    false
}

fn graph_symbol_turn_left(symbol: Symbol) -> bool {
    if symbol.has(SYMBOL_MATCHES_COMMIT) && symbol.has(SYMBOL_CONTINUED_RIGHT) && !symbol.has(SYMBOL_CONTINUED_DOWN) {
        return false;
    }

    if symbol.has(SYMBOL_CONTINUE_SHIFT) {
        return false;
    }

    if symbol.has(SYMBOL_CONTINUED_UP) || symbol.has(SYMBOL_NEW_COLUMN) || symbol.has(SYMBOL_BELOW_COMMIT) {
        if symbol.has(SYMBOL_MATCHES_COMMIT) {
            return true;
        }

        if symbol.has(SYMBOL_SHIFT_LEFT) {
            return true;
        }
    }

    false
}

fn graph_symbol_turn_down_cross_over(symbol: Symbol) -> bool {
    if !symbol.has(SYMBOL_CONTINUED_DOWN) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_RIGHT) {
        return false;
    }

    if !symbol.has(SYMBOL_PARENT_RIGHT) && !symbol.has(SYMBOL_FLANKED) {
        return false;
    }

    if symbol.has(SYMBOL_FLANKED) {
        return true;
    }

    if symbol.has(SYMBOL_MERGE) {
        return true;
    }

    false
}

fn graph_symbol_turn_down(symbol: Symbol) -> bool {
    if !symbol.has(SYMBOL_CONTINUED_DOWN) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_RIGHT) {
        return false;
    }

    true
}

fn graph_symbol_merge(symbol: Symbol) -> bool {
    if symbol.has(SYMBOL_CONTINUED_DOWN) {
        return false;
    }

    if !symbol.has(SYMBOL_PARENT_DOWN) {
        return false;
    }

    if symbol.has(SYMBOL_PARENT_RIGHT) {
        return false;
    }

    if symbol.has(SYMBOL_CONTINUED_RIGHT) {
        return false;
    }

    true
}

fn graph_symbol_multi_merge(symbol: Symbol) -> bool {
    if !symbol.has(SYMBOL_PARENT_DOWN) {
        return false;
    }

    if !symbol.has(SYMBOL_PARENT_RIGHT) && !symbol.has(SYMBOL_CONTINUED_RIGHT) {
        return false;
    }

    true
}

fn graph_symbol_vertical_bar(symbol: Symbol) -> bool {
    if symbol.has(SYMBOL_EMPTY) {
        return false;
    }

    if symbol.has(SYMBOL_SHIFT_LEFT) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_DOWN) {
        return false;
    }

    if symbol.has(SYMBOL_CONTINUED_UP) {
        return true;
    }

    if symbol.has(SYMBOL_PARENT_RIGHT) {
        return false;
    }

    if symbol.has(SYMBOL_FLANKED) {
        return false;
    }

    if symbol.has(SYMBOL_CONTINUED_RIGHT) {
        return false;
    }

    true
}

fn graph_symbol_horizontal_bar(symbol: Symbol) -> bool {
    if !symbol.has(SYMBOL_NEXT_RIGHT) {
        return false;
    }

    if symbol.has(SYMBOL_SHIFT_LEFT) {
        return true;
    }

    if symbol.has(SYMBOL_CONTINUED_DOWN) {
        return false;
    }

    if !symbol.has(SYMBOL_PARENT_RIGHT) && !symbol.has(SYMBOL_CONTINUED_RIGHT) {
        return false;
    }

    if symbol.has(SYMBOL_CONTINUED_UP) && !symbol.has(SYMBOL_CONTINUED_UP_LEFT) {
        return false;
    }

    if !symbol.has(SYMBOL_BELOW_COMMIT) {
        return true;
    }

    false
}

fn graph_symbol_multi_branch(symbol: Symbol) -> bool {
    if symbol.has(SYMBOL_CONTINUED_DOWN) {
        return false;
    }

    if !symbol.has(SYMBOL_CONTINUED_RIGHT) {
        return false;
    }

    if symbol.has(SYMBOL_BELOW_SHIFT) {
        return false;
    }

    if symbol.has(SYMBOL_CONTINUED_UP) || symbol.has(SYMBOL_NEW_COLUMN) || symbol.has(SYMBOL_BELOW_COMMIT) {
        if symbol.has(SYMBOL_MATCHES_COMMIT) {
            return true;
        }

        if symbol.has(SYMBOL_SHIFT_LEFT) {
            return true;
        }
    }

    false
}

/// The glyph class of a non-commit symbol: the case it hits in the `if` chain shared by
/// the C functions `graph_symbol_to_utf8()`, `graph_symbol_to_chtype()` and
/// `graph_symbol_to_ascii()`.
fn graph_symbol_classify(symbol: Symbol) -> u8 {
    if graph_symbol_cross_merge(symbol) {
        return GLYPH_CROSS_MERGE;
    }

    if graph_symbol_vertical_merge(symbol) {
        return GLYPH_VERTICAL_MERGE;
    }

    if graph_symbol_cross_over(symbol) {
        return GLYPH_CROSS_OVER;
    }

    if graph_symbol_vertical_bar(symbol) {
        return GLYPH_VERTICAL_BAR;
    }

    if graph_symbol_turn_left(symbol) {
        return GLYPH_TURN_LEFT;
    }

    if graph_symbol_multi_branch(symbol) {
        return GLYPH_MULTI_BRANCH;
    }

    if graph_symbol_horizontal_bar(symbol) {
        return GLYPH_HORIZONTAL_BAR;
    }

    if graph_symbol_forks(symbol) {
        return GLYPH_FORKS;
    }

    if graph_symbol_turn_down_cross_over(symbol) {
        return GLYPH_TURN_DOWN_CROSS_OVER;
    }

    if graph_symbol_turn_down(symbol) {
        return GLYPH_TURN_DOWN;
    }

    if graph_symbol_merge(symbol) {
        return GLYPH_MERGE;
    }

    if graph_symbol_multi_merge(symbol) {
        return GLYPH_MULTI_MERGE;
    }

    GLYPH_BLANK
}

/* The classification only looks at `merge` and the 16 flags after it: 17 bits. */
const GLYPH_KEY_SHIFT: u32 = 11;
const GLYPH_KEY_BITS: u32 = 17;
const _: () = assert!(SYMBOL_MERGE == 1 << GLYPH_KEY_SHIFT && SYMBOL_EMPTY == 1 << (GLYPH_KEY_SHIFT + GLYPH_KEY_BITS - 1));

/// Memo of `graph_symbol_classify()`: glyph class + 1, 0 = not computed yet.  (Zeroed
/// static: pages that are never looked at cost nothing.)
static GLYPH_TABLE: Global<[u8; 1 << GLYPH_KEY_BITS]> = Global::new([0; 1 << GLYPH_KEY_BITS]);

/// `graph_symbol_classify()`, memoized.
#[inline]
fn graph_symbol_glyph(symbol: Symbol) -> u8 {
    let key = ((symbol.0 >> GLYPH_KEY_SHIFT) & ((1 << GLYPH_KEY_BITS) - 1)) as usize;
    let entry = &mut GLYPH_TABLE.get()[key];

    if *entry == 0 {
        *entry = graph_symbol_classify(symbol) + 1;
    }
    *entry - 1
}

static GLYPH_UTF8: [&str; GLYPHS] = ["  ", "─┼", "─┤", "─│", " │", "─╯", "─┴", "──", " ├", "─╭", " ╭", "─╮", "─┬"];

static GLYPH_ASCII: [&str; GLYPHS] = ["  ", "-+", "-|", "-|", " |", "-'", "-+", "--", " +", "-.", " .", "-.", "-+"];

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
        GLYPH_CROSS_MERGE => [ACS_HLINE(), ACS_PLUS()],
        GLYPH_VERTICAL_MERGE => [ACS_HLINE(), ACS_RTEE()],
        GLYPH_CROSS_OVER => [ACS_HLINE(), ACS_VLINE()],
        GLYPH_VERTICAL_BAR => [space, ACS_VLINE()],
        GLYPH_TURN_LEFT => [ACS_HLINE(), ACS_LRCORNER()],
        GLYPH_MULTI_BRANCH => [ACS_HLINE(), ACS_BTEE()],
        GLYPH_HORIZONTAL_BAR => [ACS_HLINE(), ACS_HLINE()],
        GLYPH_FORKS => [space, ACS_LTEE()],
        GLYPH_TURN_DOWN_CROSS_OVER => [ACS_HLINE(), ACS_ULCORNER()],
        GLYPH_TURN_DOWN => [space, ACS_ULCORNER()],
        GLYPH_MERGE => [ACS_HLINE(), ACS_URCORNER()],
        GLYPH_MULTI_MERGE => [ACS_HLINE(), ACS_TTEE()],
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

/*
 * Horizontal cross-over mode (upstream PR #945, `commit-title-graph =
 * v2-horizontal-crossover`): where a horizontal line crosses a vertical one the horizontal
 * line is drawn (C `graph_symbol_to_*_horiz()`), in the colour of the line it belongs to
 * (C `graph_symbol_recolor()`), instead of the vertical line in its colour with a
 * miscoloured dash.
 *
 * Two deliberate differences from the PR's C code, which tests the raw
 * `graph_symbol_cross_over()` / `graph_symbol_turn_down_cross_over()` predicates ahead
 * of everything else:
 *
 * * The predicates are only meaningful at their place in the `if` chain of
 *   `graph_symbol_to_utf8()`.  `graph_symbol_turn_down_cross_over()` also holds for
 *   symbols an earlier case draws as "─╯" or "──", which the PR then turns into " ╭"
 *   (about 16000 symbols in git.git's history).  Here the substitution applies to what is
 *   drawn as "─│" and "─╭" otherwise, i.e. to the glyph class.
 * * The PR recolours every cross-over of a row with the colour of the row's rightmost
 *   merge or turn-left symbol, which is wrong for a row with more than one horizontal
 *   line (e.g. a column shifting left next to a merge).  Here a cross-over takes the
 *   colour of the right end of the horizontal line running through it.  For a row with
 *   a single horizontal line the result is the same.
 */

/// Whether the left character of the glyph is a horizontal line.
#[inline]
fn glyph_continues_left(glyph: u8) -> bool {
    !matches!(glyph, GLYPH_BLANK | GLYPH_VERTICAL_BAR | GLYPH_FORKS | GLYPH_TURN_DOWN)
}

/// C `graph_symbol_to_utf8_horiz()`.
pub fn graph_symbol_to_utf8_horiz(symbol: GraphSymbol) -> &'static [u8] {
    if !symbol.commit() {
        match symbol.glyph() as u8 {
            GLYPH_CROSS_OVER => return "──".as_bytes(),
            GLYPH_TURN_DOWN_CROSS_OVER => return " ╭".as_bytes(),
            _ => {}
        }
    }
    graph_symbol_to_utf8(symbol)
}

/// C `graph_symbol_to_chtype_horiz()`.
pub fn graph_symbol_to_chtype_horiz(symbol: GraphSymbol) -> [chtype; 2] {
    if !symbol.commit() {
        match symbol.glyph() as u8 {
            GLYPH_CROSS_OVER => return [ACS_HLINE(), ACS_HLINE()],
            GLYPH_TURN_DOWN_CROSS_OVER => return [b' ' as chtype, ACS_ULCORNER()],
            _ => {}
        }
    }
    graph_symbol_to_chtype(symbol)
}

/// C `graph_symbol_to_ascii_horiz()`.
pub fn graph_symbol_to_ascii_horiz(symbol: GraphSymbol) -> &'static [u8] {
    if !symbol.commit() {
        match symbol.glyph() as u8 {
            GLYPH_CROSS_OVER => return b"--",
            GLYPH_TURN_DOWN_CROSS_OVER => return b" .",
            _ => {}
        }
    }
    graph_symbol_to_ascii(symbol)
}

/// C `graph_symbol_recolor()`: recolour the cross-over symbols of a row so that they
/// continue the horizontal line they are part of.  Scans from the right; `line` is the
/// colour of the right end of the horizontal line that reaches the current symbol.
pub fn graph_symbol_recolor(symbols: &mut [GraphSymbol]) {
    let mut line: Option<u32> = None;

    for symbol in symbols.iter_mut().rev() {
        if symbol.commit() {
            line = None;
            continue;
        }

        let glyph = symbol.glyph() as u8;

        if glyph == GLYPH_CROSS_OVER {
            if let Some(color) = line {
                symbol.set_color(color as usize);
            }
        } else if !glyph_continues_left(glyph) {
            line = None;
        } else if line.is_none() {
            line = Some(symbol.color());
        }
    }
}

/* C `graph_foreach_symbol()` is `Graph::foreach_symbol()`; `graph_foreach_symbol_horiz()`
 * is `Graph::symbols_horiz()`. */

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{init_graph, Graph, GraphImpl};
    use crate::types::GraphDisplay;

    /// Straight ports of the C helpers that `graph_generate_symbols()` replaces.
    mod reference {
        use super::super::*;

        pub fn continued_down(row: &GraphRow, next_row: &GraphRow, pos: usize) -> bool {
            if row.columns[pos].id != next_row.columns[pos].id {
                return false;
            }

            if row.columns[pos].symbol.has(SYMBOL_SHIFT_LEFT) {
                return false;
            }

            true
        }

        pub fn shift_left(row: &GraphRow, prev_row: &GraphRow, pos: usize) -> bool {
            if !graph_column_has_commit(&row.columns[pos]) {
                return false;
            }

            for i in (0..pos).rev() {
                if !graph_column_has_commit(&row.columns[i]) {
                    continue;
                }

                if row.columns[i].id != row.columns[pos].id {
                    continue;
                }

                if !continued_down(prev_row, row, i) {
                    return true;
                }

                break;
            }

            false
        }

        pub fn new_column(row: &GraphRow, prev_row: &GraphRow, pos: usize) -> bool {
            if !graph_column_has_commit(&prev_row.columns[pos]) {
                return true;
            }

            for i in pos..row.columns.len() {
                if row.columns[pos].id == prev_row.columns[i].id {
                    return false;
                }
            }

            true
        }

        pub fn continued_right(row: &GraphRow, pos: usize, commit_pos: usize) -> bool {
            let end = if pos < commit_pos { commit_pos } else { row.columns.len() };

            for i in pos + 1..end {
                if row.columns[pos].id == row.columns[i].id {
                    return true;
                }
            }

            false
        }

        pub fn continued_left(row: &GraphRow, pos: usize, commit_pos: usize) -> bool {
            let start = if pos < commit_pos { 0 } else { commit_pos };

            for i in start..pos {
                if !graph_column_has_commit(&row.columns[i]) {
                    continue;
                }

                if row.columns[pos].id == row.columns[i].id {
                    return true;
                }
            }

            false
        }

        pub fn parent_down(parents: &GraphRow, next_row: &GraphRow, pos: usize) -> bool {
            for parent in &parents.columns {
                if !graph_column_has_commit(parent) {
                    continue;
                }

                if parent.id == next_row.columns[pos].id {
                    return true;
                }
            }

            false
        }

        pub fn parent_right(parents: &GraphRow, row: &GraphRow, next_row: &GraphRow, pos: usize) -> bool {
            for parent in &parents.columns {
                if !graph_column_has_commit(parent) {
                    continue;
                }

                for i in pos + 1..next_row.columns.len() {
                    if parent.id != next_row.columns[i].id {
                        continue;
                    }

                    if parent.id != row.columns[i].id {
                        return true;
                    }
                }
            }

            false
        }

        pub fn flanked(row: &GraphRow, pos: usize, commit_pos: usize, commit_id: GraphId) -> bool {
            let (start, end) = if pos < commit_pos { (0, pos) } else { (pos + 1, row.columns.len()) };

            for i in start..end {
                if row.columns[i].id == commit_id {
                    return true;
                }
            }

            false
        }

        pub fn below_commit(pos: usize, graph: &GraphV2) -> bool {
            if pos != graph.prev_position {
                return false;
            }

            if graph.row.columns[pos].id != graph.prev_row.columns[pos].id {
                return false;
            }

            true
        }

        /// C `graph_generate_symbols()` as written; returns the symbols.
        pub fn graph_generate_symbols(graph: &mut GraphV2, core: &mut GraphCore) -> Vec<Symbol> {
            let commits = commits_in_row(&graph.parents);
            let initial = commits < 1;
            let merge = commits > 1;
            let mut symbols = Vec::new();
            let empty_id = core.ids.intern(b"");

            colors_init(&mut graph.colors, core);

            for pos in 0..graph.row.columns.len() {
                let mut symbol = 0u32;
                let mut set = |bit: u32, value: bool| {
                    if value {
                        symbol |= bit;
                    }
                };
                let (row, prev_row, next_row, parents) = (&graph.row, &graph.prev_row, &graph.next_row, &graph.parents);
                let column = &row.columns[pos];
                let mut id = next_row.columns[pos].id;

                set(SYMBOL_COMMIT, pos == graph.position);
                set(SYMBOL_BOUNDARY, pos == graph.position && next_row.columns[pos].symbol.has(SYMBOL_BOUNDARY));
                set(SYMBOL_INITIAL, initial);
                set(SYMBOL_MERGE, merge);

                set(SYMBOL_CONTINUED_DOWN, continued_down(row, next_row, pos));
                set(SYMBOL_CONTINUED_UP, continued_down(prev_row, row, pos));
                set(SYMBOL_CONTINUED_RIGHT, continued_right(row, pos, graph.position));
                set(SYMBOL_CONTINUED_LEFT, continued_left(row, pos, graph.position));
                set(SYMBOL_CONTINUED_UP_LEFT, continued_left(prev_row, pos, prev_row.columns.len()));

                set(SYMBOL_PARENT_DOWN, parent_down(parents, next_row, pos));
                set(SYMBOL_PARENT_RIGHT, pos > graph.position && parent_right(parents, row, next_row, pos));

                set(SYMBOL_BELOW_COMMIT, below_commit(pos, graph));
                set(SYMBOL_FLANKED, flanked(row, pos, graph.position, graph.id));
                set(SYMBOL_NEXT_RIGHT, continued_right(next_row, pos, 0));
                set(SYMBOL_MATCHES_COMMIT, column.id == graph.id);

                set(SYMBOL_SHIFT_LEFT, shift_left(row, prev_row, pos));
                set(SYMBOL_CONTINUE_SHIFT, if pos + 1 < row.columns.len() { shift_left(row, prev_row, pos + 1) } else { false });
                set(SYMBOL_BELOW_SHIFT, prev_row.columns[pos].symbol.has(SYMBOL_SHIFT_LEFT));

                set(SYMBOL_NEW_COLUMN, new_column(row, prev_row, pos));
                set(SYMBOL_EMPTY, !graph_column_has_commit(&row.columns[pos]));

                if graph_column_has_commit(column) {
                    id = column.id;
                }
                if id.is_none() {
                    id = empty_id;
                }
                symbol |= get_color(&mut graph.colors, id) as u32;

                /* C writes through to the row here, which later symbols of the same row
                 * can observe (continued_down(prev_row, row, i) in shift_left() only reads
                 * the previous row's symbols, so they cannot; kept for exactness). */
                graph.row.columns[pos].symbol = Symbol(symbol);
                symbols.push(Symbol(symbol));
            }

            let id = graph.id;
            colors_remove_id(&mut graph.colors, id);
            symbols
        }
    }

    fn v2(graph: &mut Graph) -> (&mut GraphV2, &mut GraphCore) {
        match &mut graph.imp {
            GraphImpl::V2(v2) => (v2, &mut graph.core),
            _ => unreachable!(),
        }
    }

    /// Render one commit through the fast path and, on a copy of the state, through the
    /// reference port; compare the full symbols and the state afterwards.
    fn render_checked(graph: &mut Graph, canvas: &mut GraphCanvas, id: &[u8], parents: &[u8], is_boundary: bool) {
        assert!(graph.add_commit(canvas, id, parents, is_boundary));

        let expected = {
            let (state, core) = v2(graph);
            let mut copy = state.clone();
            if copy.parents.columns.is_empty() {
                graph_add_parent(&mut copy, core, None);
            }
            graph_expand(&mut copy);
            graph_generate_next_row(&mut copy);
            let symbols = reference::graph_generate_symbols(&mut copy, core);
            (symbols, copy.colors.count)
        };

        /* Run the real steps one by one to look at the row before it is committed. */
        let (state, core) = v2(graph);
        if state.parents.columns.is_empty() {
            graph_add_parent(state, core, None);
        }
        graph_expand(state);
        graph_generate_next_row(state);
        graph_generate_symbols(state, core, canvas);
        let symbols = expected.0;
        for (column, symbol) in state.row.columns.iter().zip(&symbols) {
            assert_eq!(column.symbol.has(SYMBOL_SHIFT_LEFT), symbol.has(SYMBOL_SHIFT_LEFT), "commit {:?}", bstr::BStr::new(id));
        }
        assert_eq!(state.colors.count, expected.1);
        graph_commit_next_row(state);
        state.parents.columns.clear();
        state.position = 0;
        graph_collapse(state);

        /* What is stored is what the symbols look like. */
        let rendered = graph.symbols(canvas).to_vec();
        assert_eq!(rendered.len(), symbols.len());
        for (i, (rendered, symbol)) in rendered.iter().zip(&symbols).enumerate() {
            assert_eq!(rendered.commit(), symbol.has(SYMBOL_COMMIT));
            if rendered.commit() {
                assert_eq!(rendered.boundary(), symbol.has(SYMBOL_BOUNDARY));
                assert_eq!(rendered.initial(), symbol.has(SYMBOL_INITIAL));
                assert_eq!(rendered.merge(), symbol.has(SYMBOL_MERGE));
            } else {
                assert_eq!(rendered.glyph() as u8, graph_symbol_classify(*symbol));
                assert_eq!(rendered.color() as usize, symbol.color());
            }
            if i == 0 {
                assert_eq!(rendered.merge(), symbol.has(SYMBOL_MERGE));
            }
        }
        assert_eq!(graph.is_merge(canvas), symbols[0].has(SYMBOL_MERGE));
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    /// Random histories: mostly well formed (children before parents), with a share of
    /// nonsense (unknown parents, repeated commits, parents shown before their children).
    #[test]
    fn fast_path_matches_reference() {
        const SEEDS: u64 = if cfg!(miri) { 5 } else { 40 };
        const COMMITS: u64 = if cfg!(miri) { 25 } else { 400 };

        for seed in 1..SEEDS {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let mut graph = init_graph(GraphDisplay::V2).unwrap();
            let chaos = seed % 4 == 0;
            let wide = seed % 3 == 0;
            let mut canvases = Vec::new();

            for n in 0..COMMITS {
                let id = format!("{:040x}", n);
                let mut line = id.clone();
                let nparents = match rng.below(20) {
                    0 => 0,
                    1..=11 => 1,
                    12..=17 => 2,
                    18 => 3,
                    _ => 2 + rng.below(6),
                };
                for _ in 0..nparents {
                    let distance = if wide { 1 + rng.below(60) } else { 1 + rng.below(6) };
                    let mut parent = n + distance;
                    if chaos && rng.below(10) == 0 {
                        parent = rng.below(COMMITS + 20);
                    }
                    line.push_str(&format!(" {:040x}", parent));
                }
                if chaos && rng.below(30) == 0 {
                    line.push_str("  ");
                }
                let mut canvas = GraphCanvas::default();
                let is_boundary = rng.below(25) == 0;
                render_checked(&mut graph, &mut canvas, id.as_bytes(), line.as_bytes(), is_boundary);
                canvases.push((canvas, graph.symbols(&canvas).to_vec()));
            }

            /* The canvases decode to the same symbols in any order. */
            for _ in 0..5 * COMMITS {
                let (canvas, symbols) = &canvases[rng.below(COMMITS) as usize];
                assert_eq!(graph.symbols(canvas), &symbols[..]);
            }
            for (canvas, symbols) in canvases.iter().rev() {
                assert_eq!(graph.symbols(canvas), &symbols[..]);
            }
        }
    }

    #[test]
    fn idle_columns_are_bars_or_cross_overs() {
        const IDLE: u32 = SYMBOL_CONTINUED_DOWN | SYMBOL_CONTINUED_UP;
        const NEVER_IDLE: u32 = SYMBOL_SHIFT_LEFT | SYMBOL_BELOW_SHIFT | SYMBOL_NEW_COLUMN | SYMBOL_EMPTY | SYMBOL_MATCHES_COMMIT;

        for key in 0..1u32 << GLYPH_KEY_BITS {
            let symbol = Symbol(key << GLYPH_KEY_SHIFT);
            let is_parent_of_merge = symbol.has(SYMBOL_MERGE) && symbol.has(SYMBOL_PARENT_DOWN);

            if symbol.0 & IDLE == IDLE && !symbol.has(NEVER_IDLE) && !is_parent_of_merge {
                let crossed = symbol.has(SYMBOL_FLANKED) || symbol.has(SYMBOL_MERGE) && symbol.has(SYMBOL_PARENT_RIGHT);
                assert_eq!(graph_symbol_classify(symbol), if crossed { GLYPH_CROSS_OVER } else { GLYPH_VERTICAL_BAR });
            }
        }
    }

    #[test]
    fn glyph_table_matches_classification() {
        let mut rng = Rng(42);
        for _ in 0..if cfg!(miri) { 1000 } else { 200_000 } {
            let symbol = Symbol(rng.next() as u32 & 0x0fff_ffff & !SYMBOL_COMMIT);
            assert_eq!(graph_symbol_glyph(symbol), graph_symbol_classify(symbol));
            assert_eq!(graph_symbol_glyph(symbol), graph_symbol_classify(symbol));
        }
    }

    #[test]
    fn id_compaction_is_invisible() {
        let run = |compact_every: usize| -> Vec<Vec<GraphSymbol>> {
            let mut rng = Rng(7);
            let mut graph = init_graph(GraphDisplay::V2).unwrap();
            let mut rows = Vec::new();
            for n in 0..if cfg!(miri) { 25 } else { 3000u64 } {
                if compact_every != 0 && (n as usize).is_multiple_of(compact_every) {
                    let (state, core) = v2(&mut graph);
                    graph_compact_ids(state, core);
                }
                let mut line = format!("{:040x}", n);
                for _ in 0..rng.below(4) {
                    line.push_str(&format!(" {:040x}", n + 1 + rng.below(30)));
                }
                let mut canvas = GraphCanvas::default();
                graph.add_commit(&mut canvas, &line.as_bytes()[..40], line.as_bytes(), false);
                graph.render_parents(&mut canvas);
                rows.push(graph.symbols(&canvas).to_vec());
            }
            rows
        };
        let plain = run(0);
        assert_eq!(plain, run(1));
        assert_eq!(plain, run(7));
    }
}

#[cfg(test)]
mod horizontal_crossover_tests {
    use super::*;

    fn row(cells: &[(u8, u32)]) -> Vec<GraphSymbol> {
        cells
            .iter()
            .map(|&(glyph, color)| if glyph == u8::MAX { GraphSymbol::new_commit(false, false, true) } else { GraphSymbol::new(glyph as u32, color) })
            .collect()
    }

    fn colors(symbols: &[GraphSymbol]) -> Vec<u32> {
        symbols.iter().map(|symbol| symbol.color()).collect()
    }

    const COMMIT: u8 = u8::MAX;

    #[test]
    fn symbols() {
        let cross = GraphSymbol::new(GLYPH_CROSS_OVER as u32, 1);
        let turn = GraphSymbol::new(GLYPH_TURN_DOWN_CROSS_OVER as u32, 1);
        let left = GraphSymbol::new(GLYPH_TURN_LEFT as u32, 1);

        assert_eq!(graph_symbol_to_utf8_horiz(cross), "──".as_bytes());
        assert_eq!(graph_symbol_to_utf8_horiz(turn), " ╭".as_bytes());
        assert_eq!(graph_symbol_to_ascii_horiz(cross), b"--");
        assert_eq!(graph_symbol_to_ascii_horiz(turn), b" .");
        /* Everything else is drawn as in plain v2. */
        assert_eq!(graph_symbol_to_utf8_horiz(left), graph_symbol_to_utf8(left));
        assert_eq!(graph_symbol_to_ascii_horiz(left), graph_symbol_to_ascii(left));
        let commit = GraphSymbol::new_commit(false, false, true);
        assert_eq!(graph_symbol_to_utf8_horiz(commit), graph_symbol_to_utf8(commit));
    }

    #[test]
    fn recolor() {
        /* ●─│─│─╮: the cross-overs continue the merge line, also when its colour is 0. */
        for end in [0, 5] {
            let mut symbols = row(&[(COMMIT, 0), (GLYPH_CROSS_OVER, 1), (GLYPH_CROSS_OVER, 2), (GLYPH_MERGE, end)]);
            graph_symbol_recolor(&mut symbols);
            assert_eq!(colors(&symbols), [0, end, end, end]);
        }

        /* ∙─│─╯ │ ╭─│─╯: two horizontal lines, each cross-over takes its own line's end. */
        let mut symbols = row(&[
            (COMMIT, 0),
            (GLYPH_CROSS_OVER, 1),
            (GLYPH_TURN_LEFT, 2),
            (GLYPH_VERTICAL_BAR, 3),
            (GLYPH_TURN_DOWN, 4),
            (GLYPH_CROSS_OVER, 5),
            (GLYPH_TURN_LEFT, 6),
        ]);
        graph_symbol_recolor(&mut symbols);
        assert_eq!(colors(&symbols), [0, 2, 2, 3, 4, 6, 6]);

        /* ●─│─╭─╯─│─╮: a column shifting left under the merge line keeps its colours,
         * the cross-overs on both sides are the merge line's. */
        let mut symbols = row(&[
            (COMMIT, 0),
            (GLYPH_CROSS_OVER, 1),
            (GLYPH_TURN_DOWN_CROSS_OVER, 2),
            (GLYPH_TURN_LEFT, 2),
            (GLYPH_CROSS_OVER, 3),
            (GLYPH_MERGE, 4),
        ]);
        graph_symbol_recolor(&mut symbols);
        assert_eq!(colors(&symbols), [0, 4, 2, 2, 4, 4]);

        /* │ │ │: nothing to do. */
        let mut symbols = row(&[(GLYPH_VERTICAL_BAR, 1), (GLYPH_VERTICAL_BAR, 2)]);
        graph_symbol_recolor(&mut symbols);
        assert_eq!(colors(&symbols), [1, 2]);
    }
}
