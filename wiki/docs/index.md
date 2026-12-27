# tig-rs

tig-rs is a Rust port of [tig](https://github.com/jonas/tig), the text-mode interface for Git. It
keeps tig's command line, key bindings and `~/.tigrc`, needs less time and memory, and adds the
features on these pages.

[![The main view with a commit graph, and below it a side-by-side diff with syntax highlighting](screens/overview.png){ width="796" }](screens/overview.png)

This screen uses three of them:

```text title="~/.config/tig-rs/config"
set diff-layout = side-by-side
set syntax-highlight = yes
set diff-highlight = yes
set diff-view = line-number:yes,interval=1 text
```

## What is new

| Feature | How to use it |
|---|---|
| [Side-by-side diffs](features/side-by-side.md) | `set diff-layout = side-by-side` |
| [Syntax highlighting in diffs](features/syntax-highlighting.md) | `set syntax-highlight = yes` |
| [Changed parts of lines](features/diff-highlight.md), without Perl | `set diff-highlight = yes` |
| [Line numbers of the files in diffs](features/file-line-numbers.md) | `set diff-file-line-number = yes` |
| [Wrapped lines](features/wrapped-lines.md) that work everywhere | `set wrap-lines = yes` |
| [Staging](features/staging.md) of wrapped lines, empty and renamed files | ++1++, ++2++ and ++"u"++ as usual |
| [Rewording commits](features/reword.md) | ++"e"++ on a commit message |
| [Choosing the tags in `Refs:`](features/describe.md) | `tig-rs show --describe=...` |
| [Editing and history at the prompts](features/prompts.md) | the keys of readline |
| [Confirmation and help for your own keys](features/keys.md) | `?:` and `# comment` in `bind` |
| [Clearer commit graph](features/graph.md) | `v2-horizontal-crossover` |
| [Quiet loading, window title](features/loading.md) | `show-loading`, `terminal-title` |
| [Built-in history reader](features/history-reader.md) | `set history-reader = builtin` |
| [Commit-graph cache](features/commit-graph-cache.md) | `set commit-graph-cache = yes` |
| [SHA-256 and empty repositories](features/repositories.md) | nothing to set |

Apart from the symbols of the commit graph, tig-rs looks like tig until you turn something on. For what is the same as
in tig, see its [manual](https://github.com/qq88976321/tig-rs/blob/master/doc/manual.adoc) and [tigrc(5)](https://github.com/qq88976321/tig-rs/blob/master/doc/tigrc.5.adoc).
