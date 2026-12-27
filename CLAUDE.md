# tig-rs

Rust port of tig, the text-mode interface for Git. In this order: the same behaviour as upstream,
less time and memory, clean code. Read [PORTING.md](PORTING.md) before changing `src/`.

## Rules

- Fidelity beats elegance: function names and control flow follow the C code. Do not restructure or
  reformat (there is no `cargo fmt` here), and keep comments about differences from C.
  `src/history_reader/` is new code without a C counterpart; ordinary Rust style applies.
- Behaviour changes only on purpose, with a test in `test/` and an entry in `NEWS-rs.md`. Messages,
  exit codes and the git commands in `TIG_TRACE` are behaviour, too.
- What users see of a new feature gets a page in `wiki/docs/`. After a change to what tig-rs draws, run
  `just wiki-screens`: only screenshots that really changed differ.
- Text is bytes (`&[u8]`), never `str`: what git prints does not have to be UTF-8.
- Never keep a reference from `Global::get()` or a view handle across a call that may reach the same
  data. The compiler does not notice it; `just miri` does,
  in what the unit tests reach.
- `src/history_reader/` must print what `git log` prints, byte by byte, or leave the work to git;
  `test/history-reader/SPEC.md` decides. Do not adapt its tests to the implementation.
- Files in `test/`, `doc/` and `contrib/`, and `tigrc`, come from upstream if they are in
  `git ls-tree -r --name-only e8c7fa8`. One that is changed for the first time gets
  the line "Modified from upstream tig for tig-rs by ..." like the others; the GPL asks for it.

## Checks

| Command | What it checks | Time |
|---|---|---|
| `just lint` | shell scripts, Clippy, dependencies | seconds |
| `just test-unit` | units, and tables and base modules against recorded C output | seconds |
| `just test-screen [test/<dir>]` | screens, with a script of commands | 2 minutes |
| `just test-terminal [word]` | keys, text and cursor at the prompts, in tmux | seconds |
| `just test-history-reader` | the built-in history reader against git; `--full` after changes to it | 1 minute, `--full` 15 |
| `just miri [test]` | undefined behaviour in the unit tests; after changes to `unsafe` code or `Global` | 4 minutes, one test: seconds |
| `just fuzz [seconds]` | input that breaks the parsers, the graph or the display of text; after changes to them | 1 minute |

`just test-screen` without arguments deletes `test/tmp`, so do not run it twice at once in the same checkout.
For keys, prompts, colours and anything that a user sees, also use the `verify-tig-rs` skill.

Claims about speed need numbers from `bench/`, or from `test/history-reader/speed` for the reader.
Findings from earlier measurements are in `INTEGRATION_NOTES.md`, a historical record.
