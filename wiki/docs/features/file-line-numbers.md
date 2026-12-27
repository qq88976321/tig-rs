# Line numbers of the files

```text title="~/.config/tig-rs/config"
set diff-file-line-number = yes
set diff-view = line-number:yes,interval=1 text
set stage-view = line-number:yes,interval=1 text
```

The line number column of the diff and stage views then shows where a line is in the file, instead of
where it is in the view: the old number for removed lines, the new one for all others.

=== "numbers of the file"

    [![The same diff with the numbers 1 to 7 and 22 to 28 for its two chunks](../screens/numbers-file.png){ width="536" }](../screens/numbers-file.png)

=== "numbers of the view"

    [![A diff with lines numbered from 13 to 34](../screens/numbers-view.png){ width="536" }](../screens/numbers-view.png)

The column has to be enabled, which the other two lines do.

## Going to a line

`:25` then goes to line 25 of the file that the cursor is in, or to the closest line that the diff shows:

[![The cursor on line 25 of the file, which the title calls line 31 of 34](../screens/numbers-goto.png){ width="536" }](../screens/numbers-goto.png)

The title of the view still counts the lines of the view. The option has no effect on word diffs.
