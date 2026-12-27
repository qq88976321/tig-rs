# Side-by-side diffs

```text title="~/.config/tig-rs/config"
set diff-layout = side-by-side
set diff-view = line-number:yes,interval=1 text
```

The diff view then shows the old lines on the left and the new ones on the right. The second line is
optional: it adds the line numbers of both files.

=== "side-by-side"

    [![A diff with the old lines on the left and the new lines on the right](../screens/diff-side-by-side.png){ width="796" }](../screens/diff-side-by-side.png)

=== "unified"

    [![A diff with the old and new lines below each other](../screens/diff-unified.png){ width="796" }](../screens/diff-unified.png)

`:toggle diff-layout` switches between the two while you read.

## Long lines

With `set wrap-lines = yes` each side is wrapped in its own column:

[![A side-by-side diff in which each long line continues in its own column](../screens/diff-side-by-side-wrap.png){ width="731" }](../screens/diff-side-by-side-wrap.png)

## Good to know

- ++"e"++ (edit), ++"b"++ (blame) and other commands use the new line, or the old one if there is no new line
  next to it.
- The unified layout stays for merges, word diffs, an external `diff-highlight` program, views with
  less than 100 columns, and the stage view.
- It goes well with [syntax highlighting](syntax-highlighting.md) and
  [changed parts of lines](diff-highlight.md).
