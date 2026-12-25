# Integration notes

Log of the integration, debugging and optimisation passes, newest findings at the bottom.
**This is a historical record:** numbers and "this branch" describe the tree at the time of
each entry, before the behaviour changes listed in NEWS-rs.md. PORTING.md describes the current
code.

## How things are tested

* Upstream suite: `./run-tests.sh test/<dir>` (needs `cargo build --release`).
  `test/tigrc/tigrc-manpage-examples-test` reads `doc/tigrc.5.adoc`, which is vendored from
  upstream like the manual next to it; without it the test produces no result for *any* binary.
* Differential testing against the C binary (not part of the repo, easy to recreate):
  1. *script mode*: an upstream-style `x-test` script run twice (PATH pointing at the Rust
     or the C binary) and `diff -r` of every `:save-display` screen, stderr and `TIG_TRACE`.
  2. *real terminal*: both binaries driven inside `tmux` (`new-session -x 100 -y 30`,
     `send-keys`, `capture-pane -p -e`), which exercises what the suite never does: real
     key input (`wgetch`, escape sequences, prompt editing), colours/attributes, mouse
     reports, `SIGWINCH` resizing, external commands and the editor round trip.
     Remember that in a split view the *new* view gets the focus and `<Up>/<Down>` drive
     the parent view; scripts that assume otherwise just quit early (in both binaries).

## State of the merged port (first end-to-end runs)

Contrary to expectation the merged modules worked almost out of the box: `--version`, `-h`,
option errors, `tig status|show|log|refs|diff`, pager mode, the help view and every test
that does not reach a stubbed module passed on the very first run. Everything listed under
"Findings" was found by differential testing against the C binary, not by the upstream suite.

Verified combinations (suite = all 18 upstream test dirs, 602 assertions with the C binary):

| tree | result |
|------|--------|
| this branch alone (main view, graph-v1, blame, tree, grep, test-graph still stubs) | every assertion that does not reach a `todo!()` passes; the failures are exactly the tests that open one of the stubbed views |
| this branch + `port/maingraph` + `port/misc`, their files copied over a scratch copy; a trial octopus merge of the three branches is conflict-free | **602/602 assertions pass, 0 failures** (3 tests skip themselves, as with C) |

What the differential runs covered without finding a difference (C vs Rust, byte-identical
screens incl. colour attributes unless noted): status/stage (update, revert, split chunk,
single lines, untracked, renames, type changes, conflicts), diff/show/log
(context, ignore-space, word-diff, diff-highlight off, wrap, line numbers, horizontal
scroll, search with regex/ignore-case/wrap-search, blob from diff), refs (sorting,
formats, checkout/delete prompts), pager from a pipe and from a file (binary data, NUL
bytes, 70 kB lines, no trailing newline), main/blame/tree/grep/stash/reflog navigation,
help view with user bindings, prompt editing, external commands (`!`, `!@`, `!?`, `!<`,
`!>`, `!+`), editor round trip, mouse reports, `SIGWINCH` resizes down to 50x10, signals
(HUP/TERM/INT/PIPE/QUIT/USR1/TSTP), stdout not a tty, 104 command lines (bad options,
bad revs, `-C`, `--stdin`, empty/bare/no repository, tiny terminals: exit codes, stderr,
`TIG_TRACE`), rendering widths of ~7000 code points + invalid UTF-8 + ZWJ/combining
sequences, ISO-8859-1 commits and `encoding=` attributes, 28 random 300-400-line tigrc files
(warnings on stderr, `:save-options`, help view), a 30000-commit graph (git.git).
Also: 50 random request sequences of 40-60 steps each ("monkey" scripts mixing movement,
view switches, toggles, stage/status actions, searches and prompts, a screen dump after
every step), and the script tests re-run with a `git` wrapper that delivers the output of
`log/show/diff/blame/...` in 1500-byte chunks every 2 ms (partial lines, many
`update_view()` rounds per load). Valgrind (memcheck): the scripts above and 16 upstream
test dirs (120 tests) on the combined tree, no errors.

Known sources of *false* differences when comparing with C:

* `TIG_TRACE` lines are written by the forked children (`open_trace()` runs after `fork`),
  so the order of `git log` / `git status --porcelain` at main-view start-up is a race in
  both binaries.
* Relative dates ("N seconds ago") of the "Not Committed Yet" rows and the column width
  derived from them depend on when the view was last (re)loaded.
* Background loads (tree view author/date columns, blame) can be captured half way.
* C itself is not deterministic for a view that reloads while a split is opened (`<Enter>`
  in a maximized log view reloads it for the new `--stat` width): the title's `view->ref`
  after the reload depends on how the output was chunked. Seen once as a C-side outlier.

## Findings

* **`:save-options` wrote `format=""` for view columns without a date format** (C: `format=`).
  `format_view_column_options()` (view.c) only tests `format_option_value()`'s return value
  for NULL and then reads its own `value` buffer; for an unset `const char *` option the C
  function returns the string literal `"\"\""` *without writing the buffer*, so the buffer is
  still empty. The top-level `save_option*` path does use the returned pointer (`= ""`).
  Fixed in `view.rs::format_view_column_options`. Only visible after a `set <view>-view = ...`
  that drops the builtin `format="%Y-%m-%d"`, which the upstream tests never do.
* **Rust's runtime start-up was visible from the outside** (`src/main.rs`). std's
  `lang_start` sets `SIGPIPE` to `SIG_IGN` *before* `main`, so `tig -h | true` /
  `tig --version | true` exited 0 where C tig is killed by `SIGPIPE` (status 141: tig.c only
  ignores `SIGPIPE` after `parse_options()`), and a `SIGPIPE` disposition inherited from the
  parent was overwritten. It also polls/re-opens fds 0-2 and installs `SIGSEGV`/`SIGBUS`
  handlers on an alternate stack. The binary now has a plain C entry point
  (`#![no_main]` + `#[no_mangle] extern "C" fn main(argc, argv)`), which removes all of that
  (start-up system calls: 87 -> 65, C: 56; the rest is the loader mapping `libgcc_s`).
  `src/bin/test-graph.rs` still uses a normal Rust `main` (owned by maingraph): a
  `test-graph | head` pipeline there ends with a write error instead of `SIGPIPE`.

## Performance / memory observations (bench/run-bench.sh, this branch + maingraph + misc)

CPU is below C in every scenario (main view on git.git: 0.5 s vs 4.3 s CPU, 26 MB vs 70 MB;
pager 0.15 s vs 0.46 s, 61 MB vs 98 MB; log/diff/blame/grep 0.25-0.6x). Wall-clock numbers
of the short scenarios are dominated by `git` itself and by machine load.

One gap: the *fixed* resident size is ~0.6-0.7 MB above C (start-up 5.1 MB vs 4.4 MB;
the same offset shows in help/status/refs/tree/blame, where it is +13..20 %). It is not heap:
anonymous memory is equal (836 kB vs 812 kB at rest). It is file-backed, clean pages:
the executable (text 950 kB vs 650 kB; nearly all of it becomes resident through kernel
fault-around: 948 kB vs 492 kB) plus `libgcc_s.so` (104 kB), which Rust's std links for
the unwinder even with `panic=abort`. Things tried that do **not** help: `opt-level="s"`
(text 775 kB, RSS only -130 kB, some scenarios slower), `opt-level=2`, `-static-libgcc`
(ignored, rustc still links `-lgcc_s`). Roughly 110 kB of text is std's backtrace
symbolizer (gimli/addr2line/miniz_oxide/rustc_demangle), which stable Rust cannot drop
(`-Zbuild-std` + `panic_immediate_abort` would). `graph_v2::GLYPH_TABLE` is 128 kB of
`.bss`, but untouched pages of it cost nothing.

## `cargo test`

Was red after the merge of the interrupted ports; state now (this branch + maingraph + misc):
25 unit tests, `tests/tables.rs` and `tests/base_c_diff.rs` pass.

* `tests/c_base_diff.txt` (the C reference of the base-module differential test) had never
  been generated/committed: built `tools/base-diff/cdriver.c` against the upstream objects
  as its header says and committed the output (1425 lines).
* `tests/base_c_diff.rs` then failed in the `names` (string map, insert only) block. Not a
  `map.rs` bug: the mirror drew the three random numbers of `snprintf("v%u.%u.%u",
  rnd_n(4), rnd_n(40), rnd_n(20))` left to right, gcc evaluates the arguments right to left
  (the same trap is already commented further down in that file). Reordered; the map
  iteration order (visible in the refs view) now verifiably matches C for 5000 inserts.
* `draw::tests::hash` compared against placeholder `0` constants: filled in with values
  from `compat/hashtab.o`'s `iterative_hash()`.
* `refdb::tests::compare` asserted `v10 > v9`; C's `strcmp_numeric()` returns
  `num2 - num1`, i.e. the higher number sorts first. Test fixed, code was right.
* `src/main.rs` is `no_main` only outside `cfg(test)` (libtest brings its own `main`).
* On this branch alone the lib tests do not compile because of a stale test in `graph.rs`
  (fixed on `port/maingraph`).

## Hot-path pass (loading, drawing, per-row memory)

Findings that are not obvious from the code (details are in the doc comments named here):

* **CPU time while a view loads was mostly wake-ups, not work.**  `git log` flushes after
  every commit; a reader that keeps up sleeps and is woken once per write (~77000 times for
  git.git, both in C and in the first port).  Callgrind showed 0.55 G instructions for the
  no-graph main view (C: 1.46 G) while the measured CPU time was 0.71 s vs 0.80 s, and with
  the same data fed from a file the port needed 0.06 s (C: 0.18 s).  Two costs, measured
  with a 30-line reader (`select`+`read` loop on `git log`): a `select()` *timeout* arms and
  cancels an hrtimer per sleep (0.52 s CPU vs 0.26 s without), and the writer pays for every
  wake-up (git: 1.0 s into `/dev/null`, 1.7 s into a reader that sleeps between writes).
  `io.rs::io_wait_readable` therefore (a) bounds the wait with one standing timerfd instead
  of a per-call timeout and (b) once the output is a trickle (32 consecutive small reads)
  sleeps to the end of the 500 us period or the hang-up instead of to the next write.
  Main view without graph on git.git: wall 1.45 s -> 1.0 s (C 1.45 s), CPU 0.71 s -> 0.11 s.
  The first data of a load, a writer that pauses and the end of output are not delayed.
* `bench/measure` CPU numbers are tick based; use `valgrind --tool=callgrind` totals for
  the work itself, but remember that the number of read cycles under valgrind differs from
  a native run (fewer, larger reads), so per-cycle costs (title update, dirty redraw) are
  under-represented there.  A fake `git` in `PATH` that `cat`s a recorded `git log` output
  gives deterministic input.
* **Comparing screens including attributes:** `tmux capture-pane -e` of the C and the Rust
  binary differ in harmless ways with a normal terminfo entry, because ncurses emits
  `ech`/`rep`/`el` depending on what was on the screen before (the history of intermediate
  frames is timing dependent) and tmux then reports erased cells with default attributes.
  Use a terminfo entry without `ech`, `rep`, `el`, `el1`, `ed`, `bce`, insert/delete and
  scrolling capabilities (`infocmp -1 xterm-256color | grep -v ... | tic -x -o dir -`): then
  every cell is written explicitly and the dumps are byte-identical when the windows are.
* `draw.rs`: C calls `wchgat(win, -1, ...)` (recolour to end of line) on every attribute
  change; only the last call of a line leaves a trace.  `ChgatState` holds them back and
  makes one call per line (26 % of the instructions of a scrolling main view), with the C
  sequence as fallback wherever the left-to-right argument does not hold.
* Rows of the main view are `CommitRow` (68 bytes; ids as 20 binary bytes when they are 40
  lower case hex digits, verbatim otherwise); `main_commit(view, line)` returns the 112-byte
  working form `Commit` by value.  `ViewColumnData.id` of the main view points into one of
  four rotating slots, valid for the usual "until the next few calls" lifetime.
* Left alone on purpose: ncurses itself is now most of a scrolling main view (`waddnstr`
  costs ~600 instructions per character, `wnoutrefresh` compares the whole window);
  `BoxRec` could drop its length field (4 of 24 bytes per pager line).

## Fixed-cost pass (start-up, waiting, footprint)

What the small scenarios (start-up in a tiny repository, help, status, tree, refs, blame)
cost was not where it was looked for (option parsing, the loader); details are in
PORTING.md, "Fixed footprint":

* **60 % of the instructions of a start-up were `keyok()`**: `init_display()` disables the
  extended keys with a loop over 1489 key codes, and each call searches the whole key trie
  of ncurses.  Only the codes of the terminal description's extended capabilities can be in
  there.  17.4 M -> 7.7 M instructions (C: 17.7 M).
* **Most of the CPU time is the kernel's**, so instruction counts alone mislead: the
  keyok change removed 55 % of the instructions and 10 % of the CPU time.  `fork()` was the
  largest single item (page tables of a 4 MB process, then copy-on-write faults in the
  parent, five times per start): children are now created `vfork` style.  Start-up CPU
  3.3 ms -> 2.8 ms (C: 3.9 ms), and git starts sooner (wall 10.0 -> 9.4 ms, C 10.4 ms).
* **Waiting for a silent git cost two system calls per 500 us** (timerfd arm + poll; C: one
  `select`), which made `tree` (0.8 s of `git log --topo-order`) 10 % more expensive than
  C.  The timerfd is now only used while data flows, and a loop that only waits sleeps up
  to 10 ms at a time on all its descriptors: tree 19 ms -> 5 ms CPU (C 17 ms), blame
  43 -> 15 ms (C 70 ms), log 86 -> 57 ms (C 140 ms).
  *Later removed:* the 10 ms sleep was reverted to keep C's wake-up cadence, so these CPU
  times no longer apply; see `bench/results/comparison-rerun-git-bound.txt`.
* **RSS of the executable depends on the layout at the granularity of 64 kB windows**, and
  on the page cache state of the binary (see PORTING.md).  The previous order file (hot
  code at the end, most widely used last) left several clusters per scenario; the
  generator now optimises the modelled cost.  Text mapped in the tree scenario: 320 kB ->
  250 kB (C: 196 kB text + 196 kB of a 408 kB rodata/eh_frame mapping).  Still true: a
  scenario executes less than half of the bytes of the functions it enters (200 kB of
  functions, ~100 kB executed, at start-up), and stable Rust has no way to split functions
  by profile; `opt-level = "s"` would save another ~60-100 kB but costs 3-19 % CPU in the
  large scenarios (measured, not adopted).  `-C llvm-args=-hot-cold-split` moves 300 cold
  regions out and changes the executed set by 3 %; `-C force-unwind-tables=no` does not
  shrink `.eh_frame` on this target.
* **After 35 merged fixes the status scenario was level with C again** (4555 vs 4552 kB),
  although no function it executes had grown (174 kB before and after).  Three things,
  none of them in the merged code: (1) which folios the page cache holds a freshly linked
  binary in differs from link to link, and a 128 kB folio at a border between executed
  and unused code maps all of it: the same sources measured 4458-4548 kB over five
  links; (2) the layout had two such borders for status (its own code at the start of
  the text, the common code at the end), and the model of the generator was wrong about
  the first: a fault-around window that would begin before the mapping is moved, not
  cut, so the first page of the text always brings 64 kB, and a large folio behind it
  comes whole; (3) the annealing had not converged (4 x 8000 steps; different seeds
  differed by 2 %).  Now: the kernel's rules in the model, a cheaper evaluation and
  2 x 50000 steps, which puts all executed code in one run at the end of the text
  (status text 216-236 kB instead of 282-340); `.eh_frame` is discarded (it was mapped
  or not with `.rodata`, 0-45 kB); `io_exec()` is compiled once instead of per argument
  type (3.5 kB of the common code).  Status 4376-4416 kB, all six small scenarios at
  least 65 kB below C whether linked or copied.  What did *not* work: averaging the
  model with an optimistic one for large folios, and minimising the risk of exceeding a
  per-scenario budget; both chose layouts that measured 10-30 kB worse in start-up, help
  and status.  Tree is the scenario with the least room (its code is the outermost of
  the four tightest ones).
* **The refs of git.git (1000 tags) cost 45 kB more than in C** (16 byte slots in both
  tables, names stored twice, 72 byte refs); now ~15 kB less than C.
* Wall time of the scenarios that wait for git (log, diff, blame, tree, refs) is git's:
  `strace -f -T` shows no blocked `write()` of git in either implementation, and tig
  notices the end of the output through the pipe's hang-up, so there is nothing left to
  gain on tig's side beyond the faster start (1-2 ms).
