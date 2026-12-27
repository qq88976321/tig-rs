# Wrapped lines

```text title="~/.config/tig-rs/config"
set wrap-lines = yes
```

tig has this option, too, but much did not work with it. In tig-rs, long lines are wrapped and
everything else stays usable.

=== "wrapped"

    [![A diff in which long lines continue on the next one, behind a plus sign](../screens/wrap-on.png){ width="471" }](../screens/wrap-on.png)

=== "with line numbers"

    [![Wrapped lines with one line number for all their parts](../screens/wrap-numbers.png){ width="471" }](../screens/wrap-numbers.png)

=== "not wrapped"

    [![A diff in which long lines are cut off at the edge of the window](../screens/wrap-off.png){ width="471" }](../screens/wrap-off.png)

- The parts of a wrapped line share one line number, which is also the one that `:<number>` goes to. They
  are marked with a `+` in front, unless every line is numbered.
- The text is split for the space next to the line numbers, and split again when the window is resized.
- ++"e"++ (edit), ++"f"++ (file) and ++"b"++ (blame) use the right line of the file, also below a wrapped line.
- Lines with [highlighted parts](diff-highlight.md) and word diffs are wrapped, too.
- Wrapped lines can be [staged](staging.md).

`:toggle wrap-lines` turns it on and off while you read.
