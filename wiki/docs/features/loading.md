# Loading and window title

## Keeping the old content while loading

When you go from commit to commit with an open diff, the view is cleared until Git has answered. If that flickers,
turn it off:

```text title="~/.config/tig-rs/config"
set show-loading = no
```

The previous content then stays until the first line of the new one arrives, and the title does not count the
seconds.

## Title of the terminal window

```text title="~/.config/tig-rs/config"
set terminal-title = yes
```

The window or tab is then called `tig (<repository>): <view>`, for example `tig (linux): main`. When
tig-rs ends, terminals that support it get their previous title back.

In tmux, the title is that of the pane. To show it:

```text title="~/.tmux.conf"
set -g set-titles on
set -g set-titles-string "#T"
```
