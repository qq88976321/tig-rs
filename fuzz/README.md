# Fuzzing

`just fuzz [seconds]` feeds random variations of `seeds/` and of what was found before (`corpus/`)
to the code that reads what a repository contains, and to the line editor:

| Target | Code | Checked, apart from panics and invalid memory accesses |
|---|---|---|
| `commit` | commits and mailmaps in the history reader | both parsers find the same parents; a commit is one record of the output |
| `git_output` | authors, blame and chunk headers in `parse.rs` | fields that depend on each other agree |
| `graph` | the three kinds of graph | one commit per row; rows stay the same when others are added |
| `text` | width, tabs, arguments, `diff-highlight`, syntax highlighting, the line editor of the prompts | results stay within the text and the given limits |

It does not check that the output is right: comparing with git and with the C code does that.

An input that fails is in `artifacts/<target>/`. Run it again with
`cargo +<nightly> fuzz run --target x86_64-unknown-linux-gnu <target> <file>`; the justfile has the
version of the compiler. Fix the bug with an ordinary test, as these do not run in CI.
