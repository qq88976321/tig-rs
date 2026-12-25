# Integration notes

Running log of the integration/debugging pass (first end-to-end runs of the merged port).
Newest findings at the bottom. See PORTING.md for the design rules.

## How things are tested

* Upstream suite: `./run-tests.sh test/<dir>` (needs `cargo build --release`).
  `test/tigrc/tigrc-manpage-examples-test` reads `doc/tigrc.5.adoc`, so that one file is
  vendored from upstream (`doc/`); without it the test produces no result for *any* binary.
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
| this branch + `port/maingraph` (01c0a93) + `port/misc` (3eef260), files copied over a scratch copy | **602/602 assertions pass, 0 failures** (3 tests skip themselves, as with C) |

What the differential runs covered without finding a difference (C vs Rust, byte-identical
screens incl. colour attributes unless noted): status/stage (update, revert, split chunk,
single lines, untracked, renames, type changes, conflicts, submodule-free), diff/show/log
(context, ignore-space, word-diff, diff-highlight off, wrap, line numbers, horizontal
scroll, search with regex/ignore-case/wrap-search, blob from diff), refs (sorting,
formats, checkout/delete prompts), pager from a pipe and from a file (binary data, NUL
bytes, 70 kB lines, no trailing newline), main/blame/tree/grep/stash/reflog navigation,
help view with user bindings, prompt editing, external commands (`!`, `!@`, `!?`, `!<`,
`!>`, `!+`), editor round trip, mouse reports, `SIGWINCH` resizes down to 50x10, signals
(HUP/TERM/INT/PIPE/QUIT/USR1/TSTP), stdout not a tty, 104 command lines (bad options,
bad revs, `-C`, `--stdin`, empty/bare/no repository, tiny terminals: exit codes, stderr,
`TIG_TRACE`), rendering widths of ~7000 code points + invalid UTF-8 + ZWJ/combining
sequences, ISO-8859-1 commits and `encoding=` attributes, 28 random 400-line tigrc files
(warnings on stderr, `:save-options`, help view), a 30000-commit graph (git.git).
Valgrind (memcheck) over the same scripts: no errors.

Known sources of *false* differences when comparing with C:

* `TIG_TRACE` lines are written by the forked children (`open_trace()` runs after `fork`),
  so the order of `git log` / `git status --porcelain` at main-view start-up is a race in
  both binaries.
* Relative dates ("N seconds ago") of the "Not Committed Yet" rows and the column width
  derived from them depend on when the view was last (re)loaded.
* Background loads (tree view author/date columns, blame) can be captured half way.

## Findings

* **`:save-options` wrote `format=""` for view columns without a date format** (C: `format=`).
  `format_view_column_options()` (view.c) only tests `format_option_value()`'s return value
  for NULL and then reads its own `value` buffer; for an unset `const char *` option the C
  function returns the string literal `"\"\""` *without writing the buffer*, so the buffer is
  still empty. The top-level `save_option*` path does use the returned pointer (`= ""`).
  Fixed in `view.rs::format_view_column_options`. Only visible after a `set <view>-view = ...`
  that drops the builtin `format="%Y-%m-%d"`, which the upstream tests never do.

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
