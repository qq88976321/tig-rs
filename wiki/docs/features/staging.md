# Staging

The keys are those of tig. In the status view (++"s"++), ++enter++ opens the changes of a file, and in the
stage view:

| Key | What it stages or unstages |
|---|---|
| ++"u"++ | the chunk, or the whole file above the first chunk |
| ++1++ | the line |
| ++2++ | the part of the chunk around the line |
| ++exclam++ | reverts the chunk |
| ++backslash++ | splits the chunk |

More of it works in tig-rs.

## Wrapped lines

With `set wrap-lines = yes` tig refuses to stage anything smaller than a file in which lines are wrapped.
In tig-rs, ++1++ on any part of a wrapped line stages all of it:

=== "before"

    [![The stage view with the cursor on the second part of a wrapped line; no file is staged](../screens/stage-before.png){ width="536" }](../screens/stage-before.png)

=== "after pressing 1"

    [![The line is staged, and NOTES.md is listed below the changes to be committed](../screens/stage-after.png){ width="536" }](../screens/stage-after.png)

## Files without chunks

Empty files, pure renames and changes of the mode have no chunk. When the stage view shows several files,
++"u"++ on one of them now updates that file.

## Files added with `git add --intent-to-add`

They are listed once, as not staged, with the status `A`. ++exclam++ makes them untracked again and leaves
their content alone; it used to empty the file. Untracked links show where they point to.

=== "status view"

    [![The status view with empty.txt as an added file that is not staged](../screens/status.png){ width="536" }](../screens/status.png)

=== "a symbolic link"

    [![The stage view says "symbolic link to src/greet.rs"](../screens/symlink.png){ width="536" }](../screens/symlink.png)

## Order of the files

The stage view follows `diff.orderFile` of your Git configuration, like `git diff`:

```sh
printf '%s\n' 'src/*' 'test/*' > ~/.config/git/order
git config --global diff.orderFile ~/.config/git/order
```
