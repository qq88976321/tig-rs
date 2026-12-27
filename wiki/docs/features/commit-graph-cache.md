# Commit-graph cache

```text title="~/.config/tig-rs/config"
set commit-graph-cache = yes
```

To draw the graph, Git has to read the whole history before the first commit can be shown, unless the repository
has a [commit-graph](https://git-scm.com/docs/git-commit-graph). `git clone` does not create one. With this option
tig-rs keeps one for you, outside of the repository. In the Linux kernel's repository the first commit then appears
after 0.05 instead of 16 seconds.

## What happens

1. The first start is as slow as before. When the main view has loaded, the cache is written in the background.
2. From the next start on, the first commits appear at once.
3. Later starts add the new commits.

It applies to repositories with at least 10,000 commits that have no commit-graph of their own. For the kernel,
writing takes about 17 seconds, 1.4 GB of memory and 88 MB of disk space; for 80,000 commits less than a second
and 5 MB.

It can be combined with the [built-in history reader](history-reader.md).

## Size and clearing

The files are in `~/.cache/tig-rs`, or below `$XDG_CACHE_HOME` if that is set. They can be deleted at any time.

```sh
du -sh "${XDG_CACHE_HOME:-$HOME/.cache}"/tig-rs/commit-graphs/*   # size per repository
rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}/tig-rs"                   # delete everything
```

The cache of a repository that you delete stays behind. The
[README](https://github.com/qq88976321/tig-rs/blob/master/README.md#clearing-the-cache) shows how systemd can remove what is not used any more.

## Without the cache

This creates a commit-graph in the repository, which makes Git itself faster, too. tig-rs then uses that one:

```sh
git commit-graph write --reachable
```
