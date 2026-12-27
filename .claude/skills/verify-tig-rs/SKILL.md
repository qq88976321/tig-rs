---
name: verify-tig-rs
description: Drive the real tig-rs in a terminal and look at its screens. Use after a change to views, keys, options, drawing, loading or child processes, to reproduce a bug that a user sees, or to compare the behaviour with upstream's C tig.
---

# Verify tig-rs in a terminal

The screen tests (`./run-tests.sh`) run scripts of commands. They do not cover key input, prompts,
colours, resizing, or what is shown while something loads. `just test-terminal` covers the keys and
the cursor at the prompts; add a case to `test/terminal/run` for changes there. For the rest, use
the helper next to this file. It runs tig-rs in a tmux server of its own, with an empty home
directory, so neither the user's sessions nor their configuration are involved.

```sh
t=.claude/skills/verify-tig-rs/tig-session
$t doctor                          # builds the program if it is out of date
$t demo-repo <scratch>/demo        # a merge, a tag, and staged, unstaged and untracked changes
$t start -C <scratch>/demo -c 'set line-graphics = ascii' -- --all
$t keys j j j j Enter              # names of keys as in tmux: Enter, Escape, Tab, C-d, Up
$t wait '[diff]'
$t show                            # -e: with the escape sequences of the colours
$t save after-enter                # evidence in target/verify/<session>/
$t stop
```

Always `stop`, also after a failure. The evidence stays.

## What to look at

| Feature | Start with | Keys | It works if |
|---|---|---|---|
| Main view | | | the graph shows the merge, `[main] <v1.0>` is on it, the changes are above it |
| Diff | `-- show main~1` | `@` | the cursor goes to the line with `@@` |
| Split view | | `j j j Enter` | there are two title lines, `[main]` and `[diff]`; `q` closes the diff again |
| Status, staging | `-- status` | `j j j u` | the unstaged `numbers.txt` moves to the staged one, and `git -C <demo> status --short` agrees (use a new demo repository for the other rows) |
| Tree, blame | `-- blame numbers.txt` | | line 20 has another commit than its neighbours |
| Refs | `-- refs` | `j j Enter` | the history of `topic` is shown, without the merge |
| Prompt | | `:` then `toggle line-number` then `Enter` | the column appears; `:` then `Escape` changes nothing |
| Search | | `/` then `number` then `Enter`, `n` | the last line says `matches 'number' (1 of 2)`, then `(2 of 2)` |
| Pager | `sh -c 'git log \| tig-rs'` cannot be started by the helper | | use a test with `stdin` instead |
| Quitting | | `Q` | `doctor` says "ended with 0" |

For a change in one of these also try: a small window (`-s 40x10`), a resize
(`tmux -L tig-verify-default resize-window -t tig -x 60 -y 20`), and quitting while a large
repository is still loading (no `git` process may remain).

## What counts as proof

- The screen before and after the key, not only the last one.
- What git says afterwards, if the action changes the repository. Use a demo repository for
  that, never the user's.
- `target/verify/<session>/trace` has the git commands that were run. They must not change unless
  that is the purpose; `TIG_TRACE` is part of what has to stay the same.

## Compare with upstream or with an older version

```sh
TIG_SESSION=old TIG_BIN=/path/to/other/tig $t start -C <same repository>
```

Do the same in both sessions and compare what `show` prints. Upstream's tig (commit `fb7835f`) is
not part of this repository; a difference is a bug unless `NEWS-rs.md` lists it. Compare colours only
with care: tmux reports erased cells differently, see "Comparing screens" in
`INTEGRATION_NOTES.md`.

## Traps

- `wait` succeeds at once if the text is on the screen already: wait for something only the new
  screen has, like its title line.
- `start` and `show` wait until nothing changes for a moment. A large repository can still be
  loading then; `wait` for what has to appear.
- Errors in the configuration are printed before the screen is cleared. To see them, quit with `Q`
  and `show` what is left in the terminal.
- The time in the lines for changes that are not committed is that of the start.

Once it works, add a screen test for it in `test/` (see `test/API.adoc`): nobody repeats a manual check.
