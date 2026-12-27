# Syntax highlighting

```text title="~/.config/tig-rs/config"
set syntax-highlight = yes
```

The diff view then colors keywords, types, strings, numbers and comments, and marks added and removed
lines by their background.

=== "on"

    [![A diff with colored keywords, types and strings, and changed lines with a red or green background](../screens/syntax-on.png){ width="601" }](../screens/syntax-on.png)

=== "with diff-highlight"

    [![The same with a brighter background behind the words that were changed](../screens/syntax-highlight.png){ width="601" }](../screens/syntax-highlight.png)

=== "side-by-side"

    [![A side-by-side diff with syntax highlighting and line numbers](../screens/syntax-side-by-side.png){ width="796" }](../screens/syntax-side-by-side.png)

=== "off"

    [![A diff in which whole lines are red or green](../screens/syntax-off.png){ width="601" }](../screens/syntax-off.png)

The name of the file decides the language: C, C++, Dockerfile, Go, Java, JavaScript, JSON, Makefile,
Python, Ruby, Rust, shell, TOML, TypeScript and YAML. Other files look as usual.

## Colors

The defaults are for terminals with a dark background. For a light one use for example:

```text title="~/.config/tig-rs/config"
color syntax-keyword            26      default
color syntax-type               94      default
color syntax-string             28      default
color syntax-number             90      default
color syntax-comment            242     default
color syntax-add                default 194
color syntax-del                default 224
color syntax-add-highlight      default 157
color syntax-del-highlight      default 217
```

`syntax-add` and `syntax-del` are the backgrounds of changed lines. Those that end in `-highlight` are for
the part that [`diff-highlight`](diff-highlight.md) marks.

## Good to know

- It needs a terminal with 256 colors. If nothing changes, check that `tput colors` prints 256 or more.
- Only the lines in the diff are looked at, so a comment or string that starts above a chunk may not be
  recognized.
- Merges, word diffs, the output of an external `diff-highlight` program and all other views are shown as
  before.
