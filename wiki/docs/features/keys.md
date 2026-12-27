# Keys and menus

## Asking first

A `?` in front of a command makes tig-rs ask before it runs. In tig that only works for external commands; in
tig-rs also for internal ones, which start with a colon:

```text title="~/.config/tig-rs/config"
bind generic x ?:toggle date
bind main B ?git checkout -b "%(prompt Name: )"
```

[![The last line asks "Run toggle date? &#91;Yy/Nn&#93;"](../screens/confirm.png){ width="536" }](../screens/confirm.png)

## Help for your own keys

A comment behind a `bind` line becomes the description in the help view (++"h"++). Searching the help finds it,
too.

```text title="~/.config/tig-rs/config"
bind main U !git push origin HEAD               # Publish this branch
bind main B ?git checkout -b "%(prompt Name: )" # New branch
```

[![The help view with "Publish this branch" and "New branch" next to the keys U and B](../screens/help-comments.png){ width="666" }](../screens/help-comments.png)

## Options menu

In the menu that ++"o"++ opens, ++"j"++ and ++"k"++ move, and ++"q"++ leaves it, next to the arrow keys and ++esc++.

[![The last line shows "Toggle option committer (4 of 18)"](../screens/options-menu.png){ width="536" }](../screens/options-menu.png)

## Moving in a split view

++up++ and ++down++ go to the previous and next commit, also while the diff has the focus. After
++tab++ they move the cursor in the view that you went to. Opening or maximizing a view brings back the old
behaviour. ++"j"++ and ++"k"++ always move in the view with the focus.

## Jumping to a chunk

++at++ scrolls so that the whole chunk is on the screen, not only its first line.

## Remotes in your commands

`%(remote)` of a local branch is the remote that it tracks, not always `origin`:

```text title="~/.config/tig-rs/config"
bind refs P ?git push %(remote) %(branch)       # Push to the remote of the branch
```
