# Rewording commits

Press ++"e"++ on the header or the message of a commit, in the diff or the log view. Your editor opens with the
message, and when you save it, the commit and those after it are rewritten.

1. Select the commit in the main view and press ++enter++.
2. Press ++"e"++ while the cursor is above the list of files.
3. Correct the message, save and quit.

=== "before"

    [![A commit with the message "Tune two setings"](../screens/reword-before.png){ width="536" }](../screens/reword-before.png)

=== "after"

    [![The commit has the message "Tune two settings" and another id; the last line says "Reworded commit"](../screens/reword-after.png){ width="536" }](../screens/reword-after.png)

It runs `git history reword`, which needs **Git 2.54 or newer**; with an older one, tig-rs says so. Git does
not do it if there are merges among the commits to rewrite.

!!! warning
    The ids of the commit and of all commits after it change. Do not do it with what others already have.

Further down in the diff, ++"e"++ still opens the file at the line of the cursor. In the log view it also works on
the lines of the list of files.
