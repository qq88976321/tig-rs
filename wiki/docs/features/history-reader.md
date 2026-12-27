# Built-in history reader

```text title="~/.config/tig-rs/config"
set history-reader = builtin
```

tig-rs then reads the commits for the main view itself, in several threads, instead of running `git log`. In the
Linux kernel's repository with 1.5 million commits:

| | First commit | All commits | Memory with git |
|---|---:|---:|---:|
| default | 13.2 s | 23.1 s | 2275 MB |
| `history-reader` | 1.8 s | 10.9 s | 425 MB |
| [`commit-graph-cache`](commit-graph-cache.md) | 0.04 s | 16.9 s | 601 MB |
| both | 0.04 s | 9.3 s | 334 MB |

[How this was measured](https://github.com/qq88976321/tig-rs/blob/master/bench/TUI-COMPARISON.md)

## When it is used

For the history of `HEAD` with the commit graph, which is what `tig-rs` shows without arguments. Git still does
everything else, without a message:

- other revisions, paths and filters, and the view without the graph
- repositories with notes, replaced objects, a shallow history or SHA-256
- settings such as `log.showSignature`

If something goes wrong while reading, tig-rs loads the history again with Git. What you see is the same in all
cases; please [report](https://github.com/qq88976321/tig-rs/issues) any difference.

## Is it used here?

`TIG_TRACE` writes the commands that tig-rs runs to a file. With the reader, there is no `git log` for the main view:

```sh
TIG_TRACE=/tmp/trace tig-rs
grep 'git log' /tmp/trace
```
