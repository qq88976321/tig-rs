# Configuration

tig-rs reads your tig configuration first, and then a file of its own, which has the same syntax and
takes precedence:

1. the system-wide `tigrc`
2. `~/.tigrc`, or `~/.config/tig/config`
3. `~/.config/tig-rs/config`, which the original tig does not read

Put the options on these pages into the third file. In a shared `~/.tigrc`, tig would warn about each
of them that it does not know.

```text title="~/.config/tig-rs/config"
# Diffs
set diff-layout = side-by-side
set syntax-highlight = yes
set diff-highlight = yes
set diff-file-line-number = yes
set diff-view = line-number:yes,interval=1 text

# Large repositories
set history-reader = builtin
set commit-graph-cache = yes
```

If `XDG_CONFIG_HOME` is set, it replaces `~/.config`.

## Trying an option

Options can also be set while tig-rs runs. Press ++colon++ and type for example:

```text
:set diff-layout = side-by-side
:toggle syntax-highlight
```

Or bind a key to it:

```text title="~/.config/tig-rs/config"
bind diff | :toggle diff-layout
bind diff S :toggle syntax-highlight
```

## Using another file

`TIGRC_EXTRA` names a file to read instead of `~/.config/tig-rs/config`. If it is empty, none is read.

```sh
TIGRC_EXTRA=~/review.tigrc tig-rs    # other settings for one run
TIGRC_EXTRA= tig-rs                  # only what tig reads, too
TIGRC_USER= tig-rs                   # without your tig configuration
```
