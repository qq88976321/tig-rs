# Commit graph

## Crossing lines

Where lines of the graph cross, `v2` draws the vertical one on top. `v2-horizontal-crossover` keeps the
horizontal one in one piece and in its own color, so that you can see where a merge comes from:

```text title="~/.config/tig-rs/config"
set main-view-commit-title-graph = v2-horizontal-crossover
```

=== "v2-horizontal-crossover"

    [![A commit graph in which horizontal lines are not interrupted](../screens/graph-crossover.png){ width="536" }](../screens/graph-crossover.png)

=== "v2 (default)"

    [![A commit graph in which vertical lines interrupt the horizontal ones](../screens/graph-v2.png){ width="536" }](../screens/graph-v2.png)

++"G"++ in the main view goes through all kinds of graphs: `v2`, `v2-horizontal-crossover`, `v1` and none.

## Symbols

With the default `line-graphics`, commits are a bullet, merges a diamond and the first commit is `@`. They used to
be the letters `o`, `M` and `I`.

[![A commit graph with diamonds, bullets and an at sign](../screens/graph-default.png){ width="536" }](../screens/graph-default.png)

The screens on the other pages use `set line-graphics = utf-8`.

## Options that do not go with a graph

`main-options` such as `--no-merges`, `--author=` or `--grep=` leave gaps in the history. They now turn the graph off,
like they do on the command line:

```text title="~/.config/tig-rs/config"
set main-options = --no-merges
```
