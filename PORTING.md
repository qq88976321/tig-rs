# tig-rs porting guide

Rust rewrite of [tig](https://github.com/jonas/tig) (upstream commit `fb7835f`, 2.6.1-27).
The rules the port follows, and an overview of its internal API.

## Goals (in priority order)

1. **Behaviour identical to upstream, except where [NEWS-rs.md](NEWS-rs.md) says otherwise.**
   Same command line, same tigrc language, same key bindings, same git command lines (they show
   up in `TIG_TRACE`), same screen contents byte for byte, same messages, same exit codes, same
   environment variables and files. The deliberate differences are bug fixes and ported pull
   requests. The acceptance test is the upstream test suite extended with tests for those
   changes (`test/`): `./run-tests.sh [test/dir | test/dir/x-test ...]`.
2. **Less CPU, less memory, faster wall-clock** than the C binary on the same workload.
3. Reasonably clean Rust. Fidelity beats elegance: this is a function-by-function port.

## How to port

* One C file -> one Rust module of the same name (`src/view.c` -> `src/view.rs`).
  Keep the C function names (they are already snake_case) and the C control flow so the two
  can be read side by side. Do not "improve" behaviour, messages or edge cases in passing: a
  deliberate change gets a test and an entry in NEWS-rs.md.
* Read the C first. When C behaviour depends on a subtle thing (truncation to a buffer size,
  `atoi` semantics, `strncmp` prefix matching, signedness, integer overflow, evaluation order,
  uninitialised-but-zero statics) reproduce the observable result.
* Fixed-size C buffers: Rust uses growable buffers, but keep the *observable* truncation where
  the C limit is reachable by a user (e.g. `SIZEOF_STR` = 1024 for prompt input and formatted
  messages, `SIZEOF_REF` = 256 for `view->ref`/`vid`, `SIZEOF_REV` = 65 for ids). The
  constants are in `src/tig.rs`.
* Default build configuration only: ncursesw, POSIX `regex.h` from libc, no readline, no PCRE,
  mouse support on (`NCURSES_MOUSE_VERSION`), `NDEBUG`. Code under `#ifdef HAVE_READLINE` /
  `HAVE_PCRE*` / `DEBUG` / `HAVE_EXECINFO_H` is **not** ported.

## Conventions

### Text is bytes

Everything read from git, files, the terminal or the user is `&[u8]` / `Vec<u8>` (`BString`
= `Vec<u8>` alias), never `str`/`String` — git output is not guaranteed UTF-8 and nothing may
be lossily converted. `&str` is fine for compile-time constants (names, messages, formats).
Use the `bstr` crate (`ByteSlice`) for searching/trimming. NUL-terminated C strings exist
only at FFI boundaries. `printf`-style formatting: `bformat!(...)`/`bwrite!(buf, ...)` in
`src/string.rs` (byte-exact, arguments may be `&[u8]`, `&str`, integers, `char`). The macros
take the **C format string verbatim**, including `%-*s`/`%*d`/`%.3s`/`%06o`; see "API notes".

### Global state

tig is single-threaded and built on global state; the port keeps that.

* `Global<T>` (`src/util.rs`): `static FOO: Global<T>`, `FOO.get() -> &'static mut T`.
  **Rule:** never keep a reference obtained from a global (or from a view handle) alive
  across a call that may reach the same data; re-fetch after the call. Read a field into a
  local, or re-index, instead of holding `&mut` for long stretches.
* Options: one `Options` struct, `opt()` accessor; field names = C names without the `opt_`
  prefix (`opt_show_changes` -> `opt().show_changes`).
* `argv_env` -> `argv_env()`, `repo` -> `repo()`, etc.

### Views and lines

* `struct view *` -> `V`, a `Copy` handle (raw pointer newtype with `Deref`/`DerefMut` to
  `View`). `NULL` -> `Option<V>`. Compare handles with `==`. Declare parameters `mut view: V`
  when writing through it. Never pass `&mut View` between functions.
* `struct line *` -> line **index** `usize` into `view.line: Vec<Line>`; `NULL` ->
  `Option<usize>`. C pointer arithmetic on lines becomes index arithmetic.
* `Line` is 12 bytes: `type_: LineType (u16)`, flags (`selected`, `dirty`, `cleareol`,
  `wrapped`, `commit_title`, `no_commit_refs`, `graph_indent`, `search_result`), `lineno`
  (24 bit semantics as in C), `data: u32`.
* **No per-line heap allocation.** `Line.data` is an index into a store:
  * text ("box") lines — everything created through `add_line_text*`, `add_line_format`,
    `append_line_format`, i.e. pager/diff/stage/log/blob/help-ish views — live in the view's
    built-in `BoxStore` (`view.boxes`): one contiguous text buffer plus compact cell records.
  * views with their own row type (main `Commit`, blame, tree, refs, status, grep, ...)
    keep typed rows (+ a byte arena for variable-length text) in the view's `RowStore<Row>`
    (`view.rows::<Row>()`), next to, not inside, the private state, and store the row index
    in `Line.data`.
  * `reset_view()` must drop all line data: it calls `View::reset_line_data()`, which clears
    `view.line`, `view.boxes` and the row store. There is no per-view reset hook.
* `view->private` -> typed private state owned by the view, accessed with
  `view.private::<T>()`.
* `struct view_ops` -> `ViewOps`, a `static` struct of `fn` pointers, same members as C.
* `enum request`, `enum line_type`, `enum status_code`, option enums -> Rust types defined
  next to their C counterparts (`request.rs`, `line.rs`, `util.rs`, `types.rs`). `LineType`
  is a `u16` newtype with associated consts (`LineType::DIFF_ADD`) because custom line types
  are appended at run time by `color` commands.
* Errors: `StatusCode` + `error!(fmt, ...)` (stores the custom message, returns
  `StatusCode::ERROR_CUSTOM_MESSAGE`-equivalent) + `get_status_message()`, like C.
  `die!(...)`, `report!(...)`, `warn!(...)` likewise.

### System interfaces (FFI)

* `libc` crate for POSIX (differences between systems: "Platforms"): `clone`/`execvpe`/`waitpid`/pipes/`ppoll`/`select`/signals (for how
  io.rs starts children and waits see "Fixed footprint"), `regcomp`/`regexec` (search and line rules must behave exactly like libc
  regex), `iconv`, `strftime`/`localtime_r`/`mktime`, `wordexp`, `setlocale`, `nl_langinfo`.
* ncursesw: hand-written bindings in `src/curses.rs` (only what tig uses; C macros such as
  `getmaxyx`, `COLOR_PAIR`, `ACS_*` are small Rust fns). All drawing goes through ncurses so
  terminal behaviour and `:save-display` (`mvwinnstr`) stay identical.
* Unicode width and uppercase data must match the bundled utf8proc 2.12 exactly: tables
  are generated from upstream's `compat/utf8proc*.c` into `src/utf8data.rs` by
  `tools/gen-utf8data/gen.py`.

### Performance rules

The C binary spends >90% of main-view load CPU in graph-v2 (`graph_render_parents`,
string-keyed colour hash, per-symbol `realloc`) and ~840 bytes/commit. Things we do better
without changing output:

* graph: intern commit ids to integers (compare/hash ints, not 40-char strings), no
  per-symbol reallocation, compact per-row symbol storage in an arena.
* lines: 12-byte `Line`, arena-backed row/text storage (see above), no per-line malloc/free.
* io: large reusable read buffer, lines handed out as slices into it (no copies); waits
  for git output are coalesced (`io_wait_readable`, see INTEGRATION_NOTES "Hot-path pass").
* drawing: do not recompute what has not changed; keep per-line work allocation-free.
* build: `opt-level=3`, LTO, `codegen-units=1`, `panic=abort`.

Benchmarks: `bench/` (`bench/measure` reports wall/CPU/peak-RSS of the tig process alone).

## Module overview

| group | Rust modules (C sources) |
|-------|--------------------------|
| base | string (string.c + utf8 tables), util, types, map, parse, request |
| io | io, argv, repo, watch, apps |
| config | options (+ builtin_config from tigrc), line, keys |
| ui | curses, display, prompt, ui, search |
| viewcore | view, draw |
| app | main.rs/tig (tig.c), pager, help, log, blob, refs, refdb, reflog, stash |
| maingraph | main_view (main.c), graph, graph_v1, graph_v2, bin/test-graph |
| difflike | diff, stage, status |
| misc | blame, tree, grep |
| new in tig-rs | highlight (built-in `diff-highlight`), wrap, side_by_side, syntax, line_editor, prompt_history, commit_graph_cache, history_reader/, bin/history-reader |

## API notes

`cargo test` runs the unit tests plus `tests/tables.rs`, which compares the generated tables
with a dump made from the C headers/objects (`tests/c_tables.txt`,
`tests/c_builtin_config.txt`), and `tests/base_c_diff.rs`, which compares the base modules with
the output of the C implementation (`tests/c_base_diff.txt`). Where tig-rs differs from upstream
on purpose, these references contain the tig-rs values.

### Deviations from the sections above (and why)

* **Rows are not in the private state.** `view.private` holds the per-view *state* struct
  (C `view->private`); per-line rows live in `view.rows` (`RowStore<T>`). Reason: `reset_view`
  can clear line data generically (`View::reset_line_data()`) without a per-view hook, and
  `load_view` can re-zero the private state (as C does) without touching rows.
* **`printf` formatting uses the C format string itself** (`bformat!("%-*s %06o", w, s, m)`),
  not Rust `{}` syntax and no special helpers. Reason: formats can be copied from C verbatim.
* **`Request` is an `i32` newtype** (like `LineType`), not an enum: run requests are
  `REQ_RUN_REQUESTS + n` and key codes share the number space. Both `REQ_QUIT` and
  `Request::QUIT` (`LINE_DIFF_ADD` / `LineType::DIFF_ADD`) spellings exist.
* **`void *data` + callback pairs are closures** (`foreach_request`, `foreach_key`,
  `foreach_ref`, `foreach_line_rule`, `io_load`, `string_map_foreach`, graph `foreach_symbol`,
  prompt input handlers). `struct input` therefore has no `handler`/`data` fields.
* **`union view_column_options` is a struct** (`ViewColumnOptions`, all members side by side):
  C never puns between members, and option parsing needs stable field addresses.
* **`encoding_convert()`** returns the converted bytes *without* the trailing NUL that C
  counts in `buf->size`.
* `view->pipe` is a `bool` ("an update is in progress"); the reader is always `view.io`.
* `struct key`'s union is two fields (`value`, `bytes`), the unused one zeroed.
* Not ported because the Rust design replaces them: `chunk_allocator`/`DEFINE_ALLOCATOR`
  (`Vec`), `box_sizeof`/`box_text_copy`/`add_line_alloc_` (`BoxStore`/`RowStore`),
  `string_add` (unused in C), `string_map_key_t`.

### Strings and formatting (`string.rs`, `macros.rs`)

* `BString = Vec<u8>`. C `char buf[SIZE]` that is filled by a helper -> `let mut buf =
  BString::new()` and pass the C size explicitly where C used `sizeof`:
  `string_ncopy(&mut dst, SIZEOF_REF, src)` (keeps <= size-1 bytes, stops at NUL in `src`),
  `string_format!(buf, SIZEOF_STR, "%s:%d", name, n) -> bool`,
  `string_format_from!(buf, SIZE, &mut pos, fmt, ...)`. Unlimited: `bformat!(fmt, ...) ->
  BString`, `bwrite!(&mut vec, fmt, ...)` (appends). All of these overwrite/append, they never
  write a NUL terminator.
* Format strings are C `printf` strings (`&str` or `&[u8]`): `%s %d %i %u %x %X %o %c %f %%`
  with flags, width, precision, `*`; length modifiers (`l`, `ll`, `z`, `h`) are accepted and
  ignored (the argument's own type decides). `%s` takes `&[u8]`, `&str`, `BString`, `Rev`,
  `CStr`, ... and **stops at the first NUL**, `Option<..>` prints `(null)` for `None`; `%d` /
  `%u`/`%c` take any integer (`%u` of a negative `i32` wraps like C). Differentially tested
  against libc `snprintf`.
* Every variadic C function is a plain fn taking the **formatted message** plus a macro of the
  same name taking `(fmt, args...)`: `error!() -> StatusCode`, `success!()`, `die!() -> !`,
  `warn!()`, `report!()`, `update_status!()`, `update_status_with_context!(ctx, ..)`,
  `io_open!(io, ..)`, `io_printf!(io, ..)`, `io_fprintf!(file, ..)`, `io_trace!()`,
  `draw_formatted!(view, type, ..)`, `add_line_format!(view, type, ..)`,
  `append_line_format!(view, line, ..)`. No ncurses `wprintw`: format, then `waddstr`.
* `Rev`: 41-byte commit id buffer (`Copy`, derefs to `&[u8]`) for `char id[SIZEOF_REV]`
  fields: up to 40 bytes (SHA-1) inline, no heap; longer ids (SHA-256, at most
  `SIZEOF_REV - 1` = 64 bytes) are interned once per process and the `Rev` holds the
  address.  The id length of the repository is `repo_sizeof_rev() - 1` (C
  `REPO_INFO_SIZEOF_REV`), the null id `null_id()`; `string_copy_rev(&mut rev_or_vec, src)`, `Rev::from_bytes`, `rev.is_empty()`.
* C-string semantics helpers: `cstr(bytes)` cuts at the first NUL (**use it wherever C called
  `strlen`/treated io data as a C string — lines from `io_get` may contain NULs**);
  `strcmp`/`strncmp`/`strcasecmp`/`strncasecmp`/`prefixcmp`/`suffixcmp` return C-style ints and
  treat end-of-slice as NUL; `strchr`/`strrchr`/`strstr` return offsets; `atoi`, `strtoul`,
  `isspace`/`isdigit`/... (C locale, on `u8`), `ascii_toupper/tolower`, `string_trim*` (NB
  `string_trim_end` never shortens below one byte, like C), `string_expand`, `strcmp_numeric`,
  `iscommit`, `string_isnumber`, `getenv(name) -> Option<&'static [u8]>`, `to_cstring()` for FFI.
* UTF-8 and width helpers: `unicode_width`, `utf8_char_length`, `utf8_to_unicode`, `utf8_length`,
  `utf8_width_of`, `utf8_string_contains_uppercase`. `utf8_length(string, &mut start, skip,
  &mut width, max_width, &mut trimmed, reserve, tab_size)` takes the text slice (slice it for
  C's `max_chars`) and keeps C's `*start` as a byte offset into it.

### Globals, errors (`util.rs`)

* `static X: Global<T> = Global::new(..)`; `X.get() -> &'static mut T`. Most C globals also
  have an accessor fn: `opt()`, `argv_env()`, `repo()`, `display()`, `current_view()`,
  `status_win()`, `main_view()` ... `diff_view()` etc.
* `detach(&x)` / `detach_mut(&mut x)` turn a borrow into `'static` — the Rust spelling of "C
  pointer into long-lived data". This is how `ViewColumnData` fields, `box_text()` and static
  result buffers (`mkdate`, `mkauthor`, `get_path`, `encoding_convert` ...) are produced.
  `'static` there means "valid until the owning store is modified/reset", exactly like in C.
* `StatusCode` variants are in scope by their C names (`SUCCESS`, `ERROR_OUT_OF_MEMORY`, ...).
  `error!("...")` stores the message and returns `ERROR_CUSTOM_MESSAGE`;
  `get_status_message(code) -> &'static [u8]`. `die!` runs `DIE_CALLBACK` and `exit(1)`.
* `Time { sec, tz }`, `Ident { key, name, email }` (interned, passed as `&'static Ident`).

### Views (`view.rs`)

* `V` is `Copy`; views are statics: `MAIN_VIEW: Global<View>` + `main_view() -> V` in each view
  module, `get_view(i)` / `foreach_view()` (order of `VIEW_INFO`), `view.name`, `view.ops`.
  `view.lines()` = C `view->lines`; `view.line[i]`; `view.env()`; `view.ref_`, `view.vid`
  (`BString`, limit `SIZEOF_REF`); `view.parent`/`view.prev: Option<V>`; `view.argv: Argv`;
  `view.dir: Option<BString>`; `view.columns: *mut ViewColumn` (linked list:
  `foreach_view_column(view.columns)`, `get_view_column(view, type)`; `column.opt.<kind>.<field>`).
* Flags are newtypes generated by `c_flags!` with the C constant names:
  `view_has_flags(view, VIEW_NO_FLAGS)`, `flags.has(OPEN_SPLIT)` (C `flags & X`),
  `OPEN_SPLIT | OPEN_RELOAD`, `.bits()`. Same for `WATCH_*` (`WatchTrigger`).
* `Line` (12 bytes, size asserted): `line.type_`, `line.data` (store index or `NO_DATA`),
  `line.lineno()`/`set_lineno()`, flag bits via `line.dirty()`/`set_dirty(bool)` (same for
  `selected`, `cleareol`, `wrapped`, `commit_title`, `no_commit_refs`, `graph_indent`,
  `search_result`). A C `struct line *` is a `usize` index everywhere (`ViewOps` fns included).
* **Private state**: declare `#[derive(Default)] struct FooState {..}`, put
  `private_new: Some(new_private::<FooState>)` in the `ViewOps`, access with
  `view.private::<FooState>()` (panics on a type mismatch; `try_private` for views that may be
  of another kind). `load_view` must do what C does: call `ops.done`, then
  `view.reset_private()` (fresh `Default` state = C's `memset(0)`). Shared states are embedded
  like in C (`StageState { diff: DiffState, .. }`, pager/log use the diff helpers by passing
  the `DiffState` explicitly); nothing relies on reinterpreting another view's private state.
* **Typed rows** (main, blame, tree, refs, status, grep, stash, reflog...):
  `add_line_alloc(view, Row {..}, type, custom) -> Option<usize>` pushes the row into
  `view.rows::<Row>()` and a `Line` whose `data` is the row index; read/modify with
  `view.row::<Row>(line_index)`. Variable-length text goes into the store's byte arena:
  `let title = view.rows::<Commit>().add_text(bytes)` -> `TextRef` (8 bytes, `Copy`) and back
  with `view.rows::<Commit>().text(title)`. Rows must be plain data: **no `String`/`Vec`/`Box`
  per row** (use `TextRef`, `Rev`, `&'static Ident`, `&'static Ref`, `GraphCanvas`). One row
  type per view. Lines without data: `add_line_nodata(view, type)`.
* **Box (text) lines** (pager/diff/stage/log/blob/help and section headers of other views):
  `add_line_text(view, text, type)`, `add_line_text_at(view, pos, text, type, cells)`,
  `add_line_format!`, `append_line_format!` -> text is copied into `view.boxes` (`BoxStore`),
  `line.data` = box id. Read: `box_text(view, line) -> &[u8]`, `line_box(view, line) ->
  BoxRef` (`.text`, `.cells(): &[BoxCell { type_, length }]`); change the cell list (diff
  highlighting, `diff_common_add_line`, stage chunk rewriting) with
  `view.boxes.set_cells(id, &cells)`, extend the text with `view.boxes.append_text(id, extra)`.
  A box may have zero cells (then nothing is drawn, as in C). Never keep a `box_text` slice
  across a call that adds lines or text.
* `ViewOps` (same members as C, statics named `MAIN_OPS` ...): `open(view, flags) ->
  StatusCode`; `read: Option<fn(view, Option<&mut [u8]>, force_stop) -> bool>` (`None` buffer =
  C `buf == NULL`, end of data); `draw(view, line, lineno)`; `request(view, request, line) ->
  Request`; `grep(view, line)`; `select(view, line)`; `done: Option<fn(view)>`;
  `get_column_data: Option<fn(view, line, &mut ViewColumnData) -> bool>`; `id: OpsId` replaces
  the `const char *id` pointing into `argv_env` (`ops.id.get()`); `column_bits`.
* `ViewColumnData` is `Copy` and holds borrowed (`'static`, see `detach`) values exactly like
  the C struct holds pointers: `author`/`committer: Option<&Ident>`, `commit_title`/`file_name`/
  `id`/`text: Option<&[u8]>`, `date: Option<Time>`, `file_size`/`line_number: Option<u64>`,
  `mode: Option<mode_t>`, `ref_`/`refs: Option<&Ref>`, `status: Option<u8>`, `graph:
  Option<&Graph>` + `graph_canvas: Option<GraphCanvas>`, `box_: Option<BoxRef>`, `section:
  *mut ViewColumn`. `None` = C `NULL`. Filling it must not allocate.
* History: `ViewHistory<T>` (`T` = C `state_size` payload) with `push_view_history_state`,
  `pop_view_history_state`, `reset_view_history`.
* `open_view(prev: Option<V>, view, flags)`, `open_argv(prev, view, &argv, dir, flags)`,
  `load_view(view, prev, flags)`, every `open_*_view(prev: Option<V>, ...)`: `prev` is `None`
  at start-up. `begin_update(view, dir, Option<&argv>, flags)`.
* C facts that are easy to miss: `update_view` calls `ops.read` even when the encoding
  conversion failed; `end_update` calls `ops.read(view, None, force)`; `find_line_by_type`
  uses wrapping index arithmetic; `foreach_ref` order is the libiberty hashtab iteration order
  and is visible in the refs view (`map.rs` reproduces it).

### Arguments (`argv.rs`, `git.rs`)

* Owned arrays (`const char **x = NULL; argv_append(&x, ..)`, `view.argv`, `opt().*_args`,
  run requests): `Argv` — nullable (`Argv::new()` is C `NULL`, `is_null()`, `as_option()`),
  derefs to `&[BString]`, `.vec()` for direct edits, `.take()`, `Argv::from_slice()`.
  `argv_append` skips an empty argument unless it is the first (C behaviour); `argv_free`
  empties but does not null.
* Read-only parameters are `&[S] where S: AsRef<[u8]>`: pass `&argv`, `&argv[1..]`, or a
  template built with `argv!["git", "show", &id, "--", path]` (a `[&[u8]; N]`; elements `&str`,
  `&[u8]`, `&BString`, `&Rev`, byte-string literals). **No NULL terminator anywhere.**
  The `git.h` macros are `GIT_MAIN_LOG!(..)`, `GIT_DIFF_STAGED!(..)` ... expanding to such arrays.
* `argv_format(env, &mut dst, &src, flags)`; `argv_env()` fields are `BString`s (`env.commit`,
  `env.ref_`, ...), `env.lineno: u64`, `env.goto_id: Rev`.

### Running git and reading output (`io.rs`)

* `Io` owns the pipe, the child pid and one growable read buffer. Typical use:
  `let mut io = Io::new(); if !io_run(&mut io, IO_RD, dir, &[], &argv) {..}` (`&[]` = C `env == NULL`) then
  `while let Some(line) = io_get(&mut io, b'\n', true) { .. }`, `io_error(&io)`, `io_done(&mut io)`.
* `io_get(io, sep, can_read) -> Option<&mut [u8]>` is **zero copy**: the slice points into the
  io buffer, excludes the separator, has no NUL terminator, may contain NUL bytes, may be
  edited in place, and dies at the next `io_get`/`io_done`. Copy what you keep (into a
  `RowStore`/`BoxStore`). `io_memchr(buf, Some(pos), c)` continues a search like the C helper.
* `io_run_buf(&argv, &mut buf, SIZE, dir, allow_empty)`, `io_read_buf`, `io_run_fg/bg/append`,
  `io_load(io, separators, &mut |name, value| -> StatusCode)`, `io_run_load`, `io_write`,
  `io_printf!`. View loading goes through `begin_update`/`update_view` (see the module docs of
  `io.rs` for the loop shape) and `encoding_convert(encoding, line)`.

### Graph (`graph.rs`, `graph_v1.rs`, `graph_v2.rs`)

* `init_graph(opt().. display) -> Option<Box<Graph>>`; then methods instead of C fn pointers:
  `graph.add_commit(&mut canvas, id, parents, is_boundary)`, `add_parent(Some(id))`,
  `render_parents(&mut canvas)`, `done_rendering()`, `is_merge(&canvas)`,
  `foreach_symbol(&canvas, &mut |graph, symbol, color_id, first| -> bool)`,
  `symbol_to_ascii/utf8(symbol) -> &[u8]`, `symbol_to_chtype(symbol) -> [chtype; 2]`,
  `graph.done()` (consumes the box). v1 and v2 are interchangeable behind `GraphImpl`.
* `GraphCanvas { start, size }` (8 bytes, `Copy`, lives in the commit row) refers to a row
  record in the graph's canvas arena (`GraphCore::canvas_begin` / `canvas_append_symbol` /
  `canvas_end`, read back with `Graph::symbols(&canvas)`); no per-commit allocation. Rows are
  stored as one byte per symbol, delta-coded against the previous row. `GraphSymbol(u32)`:
  colour in the low 8 bits, the generic flag bits (`commit`, `boundary`, `initial`, `merge`)
  next, and from `IMPL_SHIFT` up the *glyph class*: which case of the C
  `graph_symbol_to_*()` functions the symbol hits (the full C bit field only exists while a
  row is rendered: `Symbol` in `graph_v1.rs`/`graph_v2.rs`). Commit ids are interned to
  `GraphId(u32)` by `GraphIds` (`core.ids.intern(id)`); compare/hash the integers.
* Differential test against the C renderers: `tools/graph-difftest <git log --pretty=raw
  --parents output>...` (`tools/tgx.c` / `examples/tgx.rs`: both graph versions, ascii, utf8,
  chtype and colour-id output must be byte-identical).
* The implementation fns in `graph_vN.rs` take `(&mut GraphVN, &mut GraphCore, ..)`.

### Options, lines, keys

* `opt()` -> `Options` (field = C name minus `opt_`); C string options are
  `Option<&'static [u8]>` (leak or intern when setting; they are set a handful of times);
  `*_args` are `Argv`. `option_info()` is the mutable `OptionInfo` table (`name`, C `type_`
  string, `value: OptionValue` — typed raw pointer to the field, `flags`, `seen`);
  `column_option_info(type, &mut ViewColumnOptions)` gives the per-column tables.
  `BUILTIN_CONFIG` is generated by `build.rs` from `tigrc` (byte-identical to C, tested).
  `TIG_VERSION` and `SYSCONFDIR` come from `build.rs`, overridable by build-time env vars of
  the same name; defaults: the package version, and `$HOME/etc` (what an unconfigured upstream
  `make` yields), `/etc` without `HOME`. Release builds set `SYSCONFDIR=/etc`.
* `line.rs`: `LineType` consts under both spellings, `LINE_INFO` (name, default prefix) table,
  `get_line_type(line)`, `get_line_attr(prefix, type) -> attr_t`, `add_line_rule`,
  `get_view_attr(view, type)`/`get_view_color` in view.rs.
* `keys.rs`: `KeymapRef` is a `Copy` handle to a `Keymap` (`view.keymap: Option<KeymapRef>`);
  `Key { value, bytes, modifiers }` with `Key::from_value`/`from_bytes`; key sequences are
  `&[Key]`; `get_keys(..) -> BString`; `RunRequest { keymap, flags, argv, help }`.
* `types.rs`: C enums with their C variant names (`Author::FULL` and `AUTHOR_FULL`),
  `from_i32`, `*_MAP` tables, `enum_name()`, `map_enum()`, `find_enum_map()`.

### Curses (`curses.rs`)

* Same names as C. Macros are fns: `getmaxyx(win) -> (y, x)`, `getyx`, `getbegyx`,
  `COLOR_PAIR(n)`, `KEY_F(n)`, `ACS_HLINE()`..., `stdscr()`, `COLS()`, `LINES()`, `COLORS()`.
  Text takes bytes: `waddnstr(win, bytes, n)`, `waddstr(win, bytes)`, `mvwaddnstr`;
  `mvwinnstr(win, y, x, &mut Vec<u8>, n)`; `wchgat(win, n, attr, pair)`;
  `wattrset(win, attr_t)`; `newterm(None, out, in)`; `getmouse(&mut MEVENT)`;
  `keyname(code) -> Option<&[u8]>`. Types/constants are for ncurses 6.x x86_64 (`chtype`,
  `attr_t`, `mmask_t` = `u32`), checked against the C headers; links `ncursesw` + `tinfo`.
* Windows are `*mut WINDOW`; wrappers are safe fns (pass only live windows).

### Display, prompt, watch, refs

* `display()[i]: Option<V>`, `current_view(): usize`, `foreach_displayed_view() -> (i, V)`,
  `view_is_displayed(view)`, `report!`, `update_status!`, `get_input(prompt_pos, &mut key)`.
* `read_prompt(prompt) -> Option<BString>`; `read_prompt_incremental(prompt, edit_mode,
  allow_empty, &mut |input, key| -> InputStatus)`; `prompt_menu(prompt, &items, &mut selected)`
  with `MenuItem { hotkey, text, data }`; `prompt_yesno`.
* Watch fns take `*mut Watch` (`&mut view.watch` coerces; the address is registered in a
  global intrusive list exactly like C, and views are statics so it is stable).
* `Ref` is handed out as `&'static Ref` (`ref_.next()`, `foreach_ref_list(id)`,
  `foreach_ref(&mut |ref_| -> bool)`), ids are `Rev`.

## Platforms

Linux on x86_64 and aarch64 with glibc or musl, and macOS on aarch64. Linux x86_64 with glibc is the
reference: recorded results come from there, and only this target has the link layout described
below. What the systems have different functions for is in `src/platform.rs`:

- Children are created with `clone()` on Linux and with `fork()`, like in C, on macOS.
- musl has no `REG_STARTEND`, so the text for `regexec()` is copied.
- `wordexp()` starts a program at every call outside of glibc; `~` is expanded without it there.
- macOS has no `timerfd`: `io_can_read()` waits with `select()`, like in C.
- `open()` of `/dev/tty` never returns on macOS if the terminal was closed just before, and then
  `tcgetattr()` still succeeds; the C tig runs in circles there.
- `mode_t` has 16 bits on macOS: calculate with `i32`, as C does.

Where the C libraries differ (`strftime()` with unknown conversions and years above 9999,
`regcomp()`, `iconv()`), tig-rs does what the C tig does on the same system. `tests/curses_abi.rs`
compares `src/curses.rs` with the headers of the ncurses that is linked. ncurses 6.5 and newer limit
`LINES` and `COLUMNS` to 512, which matters for tests.

## Fixed footprint

What a run costs before it has loaded anything (peak RSS and start-up instructions of
`tig` in a tiny repository) is kept at or below the C binary.  The pieces:

- **No unwinder** (`src/main.rs`, `mod unwind_stubs`): the release profile aborts on panic,
  so the `_Unwind_*` entry points are defined in the binary.  `libgcc_s.so` is no longer
  loaded and std's backtrace symbolizer is not linked in.  Only visible effect: a Rust panic
  with `RUST_BACKTRACE` set prints no frames.
- **Link layout** (`build.rs`, only x86_64 Linux with glibc): RELR relocations (`TIG_NO_RELR=1` for a glibc older than
  2.36), no `DT_INIT`/`DT_FINI`, no `.eh_frame`/`.eh_frame_hdr` (`tools/no-eh-frame.ld`;
  nothing unwinds, and the 49 kB sat behind `.rodata` where the kernel mapped them along
  with it or not, depending on the page cache: 0-45 kB per run; `TIG_KEEP_EH_FRAME=1`
  keeps them for a debugger or profiler that unwinds by CFI), and the function order of
  `tools/symbol-order.txt` (`TIG_NO_SYMBOL_ORDER=1` to turn it off).  What a run costs is
  not the code it executes but what the kernel maps around it: the 64 kB window around
  each fault (aligned in the address space, so at a random offset in the text; cut off at
  the end of the mapping, but *moved* to its start, so executing the first page of the
  text maps its first 16 pages) and every large folio of the page cache that such a
  window reaches into, whole.  Every border between executed and unused code therefore
  costs 30-60 kB on average and up to 124 kB, depending on the run and on the folios the
  binary happens to be cached in.  The generator models exactly that (16 window offsets x
  single pages, 64 kB and 128 kB folios) and searches (simulated annealing over groups of
  functions used by the same scenarios) for the order with the smallest weighted
  expected cost.  The result is one run of executed code that ends where the text ends
  (next to `.plt`): the part every run needs last, the status view in front of it, then
  the main view, tree, help, ...; the never executed functions first.  One border per
  scenario; a scenario pays for the code of those nested inside it.
  **Regenerate the file** with `tools/gen-symbol-order.py --repo <a large repository>`
  (needs valgrind and numpy, about a minute; prints the expected kB of text per scenario)
  and rebuild after changes that add or rename hot functions, after merges and after
  toolchain updates; a stale file is harmless for behaviour but costs RSS.  Code that
  runs in the spawned child before `execve()` (`io::child_exec`) is invisible to valgrind
  and listed by name in the script (`CHILD_CODE`).
- **Cold paths out of line**: `error!`/`die!`/`warn!`/`report!` format in `#[cold]`
  functions; rarely used request handlers are `#[inline(never)]` (some `#[cold]`) so that
  the order file can move them away from the hot text.
- **Allocation policy**: read buffers start at `BUFSIZ` and get `IO_BUFSIZE` only after
  1 MB of output (`src/io.rs`); the parse arena starts with 1 kB chunks; refs and their
  names live in chunked arenas with a 16-byte-per-slot id table (`src/refdb.rs`); string
  map slots are 16 bytes (`src/map.rs`); `M_MMAP_THRESHOLD` is 32 kB (`src/main.rs`) so
  that growing line arrays do not leave holes in the heap.

- **Start-up and waiting** (`src/display.rs`, `src/io.rs`; none of it changes what is
  drawn or which commands run):
  - `init_display()` calls `keyok(code, false)` only for the key codes the terminal
    description can have defined (`curses::extended_key_code_end()`, read from `cur_term`
    the way `<term.h>`'s `CUR` macro does).  C asks for all of `KEY_MAX..2000`, and every
    call walks the whole key trie: 10 of the 17 million instructions of a C start-up.
  - Children are created with `clone(CLONE_VM | CLONE_VFORK)` (`io::spawn_child`), like
    `posix_spawn()`: no page tables are copied and the parent takes no copy-on-write
    faults afterwards.  The child runs `io::child_exec` (system calls only; the
    environment for `execvpe()` is assembled by the parent) on a buffer in the parent's
    stack frame, with all signals blocked until the handlers are reset.
  - A bounded wait (`io_can_read(io, false)`) is a `ppoll()` with the 500 us timeout of C
    as long as the pipe is silent; the shared timerfd and the coalescing of
    INTEGRATION_NOTES.md only start after 8 consecutive waits that found data.
    Like C, tig therefore wakes up 2000 times a second while `git blame` or
    `git log --topo-order` compute without printing.
- **Refs** (`src/refdb.rs`): `Ref` is 64 bytes (name as pointer + length into the name
  arena), `refs_by_name` is the C hash table with the key read through the ref (8 byte
  slots, same layout and iteration order as `map.rs`, tested against it), `refs_by_id`
  keeps 16 hash bits in the unused top of its 8 byte slot.  A repository with 1000 tags
  costs ~60 kB less than with the general string map.

Measure with `bench/run-bench.sh` (needs `BENCH_REPO`, a large git checkout; at least 7 runs: RSS varies by ±60 kB with the ASLR
alignment of the fault-around windows) and `valgrind --tool=callgrind` for instructions.
RSS of file-backed pages also depends on the page cache: a binary that was just written
(linked, copied) is completely cached and every fault maps a full window; after
`echo 1 > /proc/sys/vm/drop_caches` only what was read is, and the same binary measures
up to 100 kB less, and where the cache holds large folios (`cp` creates 64 kB ones, a
link a different mixture of 16 kB, 64 kB and 128 kB ones *every time*; visible in
`/proc/kpageflags`) whole folios are mapped.  Relinking the same sources moved the peak RSS
of the status scenario between 4458 and 4548 kB while its code had two borders in the
text.  Compare binaries in the same state, and a new layout both freshly linked and
copied.  `/proc/<pid>/smaps` (per mapping)
and `/proc/<pid>/pagemap` (per page) at exit show where the pages are.

The results in `bench/results/comparison.txt` were measured while a loop that only waits still
slept up to 10 ms at a time, which has since been removed. For the scenarios that mostly wait
for git (log, blame, tree, refs) `bench/results/comparison-rerun-git-bound.txt`, measured
without that wait, is closer to the current code.
