# tig-rs porting guide

Rust rewrite of [tig](https://github.com/jonas/tig) (upstream commit `fb7835f`, 2.6.1-27).
Upstream C sources live (read-only, for reference) in `/home/user/upstream/tig`.

## Goals (in priority order)

1. **Externally identical behaviour.** Same command line, same tigrc language, same key
   bindings, same git command lines (they show up in `TIG_TRACE`), same screen contents byte
   for byte, same messages, same exit codes, same environment variables and files. The
   upstream test suite (`test/`, 602 assertions, all passing with the C binary) is the
   acceptance test: `./run-tests.sh [test/dir | test/dir/x-test ...]`.
2. **Less CPU, less memory, faster wall-clock** than the C binary on the same workload.
3. Reasonably clean Rust. Fidelity beats elegance: this is a function-by-function port.

## How to port

* One C file -> one Rust module of the same name (`src/view.c` -> `src/view.rs`).
  Keep the C function names (they are already snake_case) and the C control flow so the two
  can be read side by side. Port **every** function, including static ones; do not leave
  `todo!()`/`unimplemented!()` behind. Do not "improve" behaviour, messages or edge cases.
* Read the C first. When C behaviour depends on a subtle thing (truncation to a buffer size,
  `atoi` semantics, `strncmp` prefix matching, signedness, integer overflow, evaluation order,
  uninitialised-but-zero statics) reproduce the observable result.
* Fixed-size C buffers: Rust uses growable buffers, but keep the *observable* truncation where
  the C limit is reachable by a user (e.g. `SIZEOF_STR` = 1024 for prompt input and formatted
  messages, `SIZEOF_REF` = 256 for `view->ref`/`vid`, `SIZEOF_REV` = 41 for ids). The
  constants are in `src/tig.rs`.
* Default build configuration only: ncursesw, POSIX `regex.h` from libc, no readline, no PCRE,
  mouse support on (`NCURSES_MOUSE_VERSION`), `NDEBUG`. Code under `#ifdef HAVE_READLINE` /
  `HAVE_PCRE*` / `DEBUG` / `HAVE_EXECINFO_H` is **not** ported in this pass.

## Conventions

### Text is bytes

Everything read from git, files, the terminal or the user is `&[u8]` / `Vec<u8>` (`BString`
= `Vec<u8>` alias), never `str`/`String` — git output is not guaranteed UTF-8 and nothing may
be lossily converted. `&str` is fine for compile-time constants (names, messages, formats).
Use the `bstr` crate (`ByteSlice`) for searching/trimming. NUL-terminated C strings exist
only at FFI boundaries. `printf`-style formatting: `bformat!(...)`/`bwrite!(buf, ...)` in
`src/string.rs` (byte-exact, arguments may be `&[u8]`, `&str`, integers, `char`), plus
explicit helpers for the few `%-*s`/`%*d`/`%.3s` style conversions.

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
    keep a typed `Vec<Row>` (+ a byte arena for variable-length text) in their private
    state and store the row index in `Line.data`.
  * `reset_view()` must drop all line data: it clears `view.boxes` and calls the private
    state's reset hook.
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

* `libc` crate for POSIX: `fork`/`execvp`/`waitpid`/pipes/`select`/signals (io.rs keeps the C
  process model), `regcomp`/`regexec` (search and line rules must behave exactly like libc
  regex), `iconv`, `strftime`/`localtime_r`/`mktime`, `wordexp`, `setlocale`, `nl_langinfo`.
* ncursesw: hand-written bindings in `src/curses.rs` (only what tig uses; C macros such as
  `getmaxyx`, `COLOR_PAIR`, `ACS_*` are small Rust fns). All drawing goes through ncurses so
  terminal behaviour and `:save-display` (`mvwinnstr`) stay identical.
* Unicode width/category/grapheme data must match the bundled utf8proc 2.12 exactly: tables
  are generated from `compat/utf8proc*.c` into `src/utf8data.rs`.

### Performance rules

The C binary spends >90% of main-view load CPU in graph-v2 (`graph_render_parents`,
string-keyed colour hash, per-symbol `realloc`) and ~840 bytes/commit. Things we do better
without changing output:

* graph: intern commit ids to integers (compare/hash ints, not 40-char strings), no
  per-symbol reallocation, compact per-row symbol storage in an arena.
* lines: 12-byte `Line`, arena-backed row/text storage (see above), no per-line malloc/free.
* io: large reusable read buffer, lines handed out as slices into it (no copies).
* drawing: do not recompute what has not changed; keep per-line work allocation-free.
* build: `opt-level=3`, LTO, `codegen-units=1`, `panic=abort`.

Benchmarks: `bench/` (`bench/measure` reports wall/CPU/peak-RSS of the tig process alone).

## Module ownership (parallel work)

Each module group has one owner at a time. Edit only files you own. If you need a change in
someone else's module (wrong/missing signature), make the smallest possible change, and list
it in your final report under "cross-module changes".

| group | Rust modules (C sources) |
|-------|--------------------------|
| base | string (string.c + utf8 tables), util, types, map (if still needed), parse, request |
| io | io, argv, repo, watch, apps |
| config | options (+ builtin_config from tigrc), line, keys |
| ui | curses, display, prompt, ui, search |
| viewcore | view, draw |
| app | main.rs/tig (tig.c), pager, help, log, blob, refs, refdb, reflog, stash |
| maingraph | main_view (main.c), graph, graph_v1, graph_v2, bin/test-graph |
| difflike | diff, stage, status |
| misc | blame, tree, grep |
