# Changed parts of lines

```text title="~/.config/tig-rs/config"
set diff-highlight = yes
```

In a line that was changed, only the part that differs is emphasized:

=== "on"

    [![A diff in which only the words that were changed are marked in the changed lines](../screens/highlight-on.png){ width="601" }](../screens/highlight-on.png)

=== "off"

    [![A diff in which whole lines are red or green](../screens/highlight-off.png){ width="601" }](../screens/highlight-off.png)

tig needs Git's `diff-highlight` script and Perl for this. tig-rs has it built in.

## Colors

```text title="~/.config/tig-rs/config"
color diff-add-highlight        black   green
color diff-del-highlight        black   red
```

## Using a program instead

Any other value is the name or path of a program to pipe the diff through:

```text title="~/.config/tig-rs/config"
set diff-highlight = diff-highlight
```

[Side-by-side diffs](side-by-side.md) and [syntax highlighting](syntax-highlighting.md) are not available
then. The `color.diff-highlight.*` settings of Git only apply to the script.
