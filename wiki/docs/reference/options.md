# New options

These are the options that tig-rs adds to those in [tigrc(5)](https://github.com/qq88976321/tig-rs/blob/master/doc/tigrc.5.adoc) of tig, or that it extends.

| Option | Values | Default | |
|---|---|---|---|
| `diff-layout` | `unified`, `side-by-side` | `unified` | [Side-by-side diffs](../features/side-by-side.md) |
| `syntax-highlight` | bool | `no` | [Syntax highlighting](../features/syntax-highlighting.md) |
| `diff-highlight` | bool, or a program | `no` | [Changed parts of lines](../features/diff-highlight.md): `yes` is now built in |
| `diff-file-line-number` | bool | `no` | [Line numbers of the files](../features/file-line-numbers.md) |
| `commit-title-graph` | also `v2-horizontal-crossover` | `v2` | [Commit graph](../features/graph.md) |
| `history-size` | number | `500` | [Prompts](../features/prompts.md): works without readline |
| `show-loading` | bool | `yes` | [Loading](../features/loading.md) |
| `terminal-title` | bool | `no` | [Window title](../features/loading.md#title-of-the-terminal-window) |
| `history-reader` | `git`, `builtin` | `git` | [Built-in history reader](../features/history-reader.md) |
| `commit-graph-cache` | bool | `no` | [Commit-graph cache](../features/commit-graph-cache.md) |

## Colors

`syntax-keyword`, `syntax-type`, `syntax-string`, `syntax-number`, `syntax-comment`, `syntax-add`, `syntax-del`,
`syntax-add-highlight` and `syntax-del-highlight`, see
[Syntax highlighting](../features/syntax-highlighting.md#colors).

## Command line

| Argument | |
|---|---|
| `--describe=<args>` | Arguments for `git describe`, see [Choosing the tags in Refs](../features/describe.md) |

## Variables

| Variable | |
|---|---|
| `%(repo:object-format)` | `sha1` or `sha256`, for your own commands |
| `TIGRC_EXTRA` | In the environment: the file to read instead of `~/.config/tig-rs/config`, see [Configuration](../configuration.md#using-another-file) |

## Files

| File | |
|---|---|
| `~/.config/tig-rs/config` | [Configuration](../configuration.md) of tig-rs alone |
| `~/.local/state/tig-rs/history` | [History](../features/prompts.md#history) of the prompts |
| `~/.cache/tig-rs` | [Commit-graph cache](../features/commit-graph-cache.md), if it is turned on |

`XDG_CONFIG_HOME`, `XDG_STATE_HOME` and `XDG_CACHE_HOME` replace the first part of these paths.
