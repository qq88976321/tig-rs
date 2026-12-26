# The `history-reader` option: what it has to do

With `set history-reader = builtin` (default: `git`) tig-rs reads the history for the main view itself
instead of running `git log`. This document is what the tests in this directory are derived from.
It describes what can be observed from outside, not how it is done. The tests are written by
somebody who has not seen the implementation, and the implementer does not change them.

**Git is always right.** What `git` prints for the same command in the same repository and
environment is the expected result, for any git version from 2.34 on.

## 1. The reader as a program

`target/release/history-reader ARGUMENTS...` is the reader on its own, for tests. It takes the
arguments that follow `git log`, in the current directory and environment.

| exit status | meaning | standard output |
|---|---|---|
| 0 | done | byte for byte that of `git log ARGUMENTS...` |
| 3 | left to git: it does not support this repository, configuration or command | empty |
| 4 | failed after output had begun, for example on a damaged object | a prefix of whole records of what git prints before it fails or finishes |

Exit status 3 and 4 come with a one-line reason on standard error. Any other status, a signal, a
panic, or running forever is a bug, whatever the repository contains. If the reader of the pipe
goes away, the program ends soon and quietly.

It must never print something else than git with status 0. When in doubt it has to use status 3.

### What it must not leave to git

Status 3 for everything would be correct but useless. It has to end with status 0 for the command
that tig-rs runs for the main view with default options:

    --encoding=UTF-8 --topo-order --date=raw --parents --no-color --show-notes
    '--pretty=format:commit %m %H %P%x00%aN <%aE> %ad%x00%cN <%cE> %cd%x00%s%x00%N%x03' --

(also with `HEAD` before the `--`) in an ordinary SHA-1 repository without notes, replacements,
grafts, or a shallow or partial history, whatever is in its commits, and with

- a branch or a detached commit as `HEAD`; in the top directory, a subdirectory, or a linked
  worktree;
- loose objects, packs, or both; loose or packed refs;
- no commit-graph, a complete one, one that lacks the newest commits, or a chain of several;
  also one that is found through `GIT_ALTERNATE_OBJECT_DIRECTORIES` as tig-rs passes it for the
  `commit-graph-cache` option;
- a `.mailmap` in the work tree, or `mailmap.file`;
- any number of roots, and merges with any number of parents.

It may ask git about single commits that are unusual, but not about more than 1% of the commits
of a normal project.

Everything else may be left to git, or be supported: other revisions, paths, filters, orders and
formats, notes, SHA-256, reftable, bare repositories, `log.*` settings that change the output, and
so on. Either way the result has to be right.

## 2. The option in tig-rs

- With the option, everything the user can see and do is the same as without it: the screens, the
  graph, `:save-view`, moving, searching, opening commits, refreshing, reloading after commits
  were added or rewritten, going to other views and back, and quitting while it still loads.
- Where the reader serves the history, tig-rs does not run `git log` for the whole history.
- Where the reader leaves the history to git, tig-rs runs `git log` as without the option, without
  a message.
- If the reader fails after output has begun, tig-rs loads the history again with git. The view
  ends up as it would without the option. An incomplete history is never shown as if it were
  complete, and no commit is shown twice.
- Without the option nothing changes: tig-rs runs the same git commands as before.
- The option can be changed while tig-rs runs; the next load uses the new value.
- Nothing is written to the repository, and no process is left behind.

## 3. Speed

- The first commit is not shown later than without the option, for small and large repositories,
  with and without a commit-graph. "Not later" means: no difference that can be told apart from
  the noise of the measurement with enough alternating runs.
- The whole history is not loaded later either.

## 4. When the program does not exist yet

The tests are added before the implementation, so they are skipped, visibly, as long as
`target/release/history-reader` does not exist. Once it does, nothing is skipped because something
does not work.
