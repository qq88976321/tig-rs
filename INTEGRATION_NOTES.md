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

## Findings

* **`:save-options` wrote `format=""` for view columns without a date format** (C: `format=`).
  `format_view_column_options()` (view.c) only tests `format_option_value()`'s return value
  for NULL and then reads its own `value` buffer; for an unset `const char *` option the C
  function returns the string literal `"\"\""` *without writing the buffer*, so the buffer is
  still empty. The top-level `save_option*` path does use the returned pointer (`= ""`).
  Fixed in `view.rs::format_view_column_options`. Only visible after a `set <view>-view = ...`
  that drops the builtin `format="%Y-%m-%d"`, which the upstream tests never do.
