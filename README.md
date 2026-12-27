# tig-rs

[![CI](https://github.com/qq88976321/tig-rs/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/qq88976321/tig-rs/actions/workflows/ci.yml)

A Rust port of [tig](https://github.com/jonas/tig), the text-mode interface for Git.

It is based on upstream commit `fb7835f` (2.6.1-27) and keeps tig's command line, key
bindings and `~/.tigrc`. On top of that it fixes a number of upstream bugs and includes
several pull requests that upstream has not merged. This is an independent project, not
an official tig release.

**[The wiki](https://qq88976321.github.io/tig-rs/) shows how to use each new feature, with screenshots.**

[![The commit graph, and below it a side-by-side diff with syntax highlighting](wiki/docs/screens/overview.png)](https://qq88976321.github.io/tig-rs/)

## Install

Linux on x86_64 and aarch64, and macOS on Apple silicon:

```sh
curl -fsSL https://raw.githubusercontent.com/qq88976321/tig-rs/master/install.sh | sh
```

The script picks the build for your system, verifies its checksum and installs `tig-rs` to
`~/.local/bin`. No root access or Rust toolchain is needed.

| Build | For | Examples |
|---|---|---|
| `x86_64-linux-glibc2.36` | glibc 2.36 and newer | Debian 12+, Ubuntu 24.04+, Fedora, Arch Linux |
| `x86_64-linux-glibc2.28` | glibc 2.28 to 2.35 | Ubuntu 20.04 and 22.04, RHEL 8 and 9 and their rebuilds |
| `aarch64-linux-glibc2.28` | glibc 2.28 and newer | the same distributions on 64-bit ARM |
| `x86_64-linux-musl`, `aarch64-linux-musl` | systems without glibc | Alpine |
| `aarch64-macos` | macOS 11 and newer | Macs with Apple silicon |

At run time tig-rs needs `git`. The builds for glibc also need the ncurses 6 wide character
library (`libncursesw6` on Debian and Ubuntu, `ncurses-libs` on Fedora and RHEL), which most
systems already have. The others contain it, and need only the description of the terminal
(`ncurses-terminfo-base` on Alpine).

Options are passed as environment variables to `sh`:

| Variable | Meaning | Default |
|---|---|---|
| `TIG_RS_VERSION` | Release to install, such as `v0.2.0` | latest release |
| `TIG_RS_INSTALL_DIR` | Target directory | `~/.local/bin` |

```sh
curl -fsSL https://raw.githubusercontent.com/qq88976321/tig-rs/master/install.sh |
  TIG_RS_VERSION=v0.2.0 TIG_RS_INSTALL_DIR="$HOME/bin" sh
```

The program is called `tig-rs`, so it does not get in the way of an installed `tig`. Both read
`~/.tigrc`, and tig-rs also has [a file of its own](#configuration). To run it as `tig`, add
`alias tig=tig-rs` to your shell's configuration. To uninstall, delete the installed `tig-rs`
file, the history of the prompts in `~/.local/state/tig-rs`, and
[the cache](#clearing-the-cache), if you turned it on.

Regular expressions, dates and the conversion of encodings come from the C library of the system,
as in upstream, so there are small differences between the systems. With musl, `history-reader =
builtin` gains less than with glibc.

Other systems, such as Macs with Intel processors and FreeBSD, are not supported.

## Build from source

You need Rust 1.95 or newer, a C compiler and the ncurses headers
(`apt install build-essential libncurses-dev git` on Debian and Ubuntu,
`apk add build-base ncurses-dev ncurses-static git` on Alpine, `brew install ncurses` on macOS):

```sh
SYSCONFDIR=/etc cargo install --git https://github.com/qq88976321/tig-rs --locked --bin tig-rs tig-rs
```

These environment variables matter at build time:

| Variable | Effect |
|---|---|
| `SYSCONFDIR` | Directory of the system-wide `tigrc`. Defaults to `$HOME/etc` of the building user, as in upstream's Makefile. |
| `TIG_NO_RELR=1` | Required on x86_64 if the binary is to run on glibc older than 2.36. |
| `TIG_NCURSES_DIR` | Prefix of the ncurses to link. Defaults to the one of Homebrew on macOS, and to that of the system elsewhere. |

## Differences from upstream

[NEWS-rs.md](NEWS-rs.md) has the full list, and [the wiki](https://qq88976321.github.io/tig-rs/) shows how to
use what is new. Some highlights:

- Side-by-side diffs with `set diff-layout = side-by-side`.
- Syntax highlighting in diffs with `set syntax-highlight = yes`.
- Line editing and a history at the prompts, without readline.
- Stage, unstage and revert single lines in the stage view with `wrap-lines` enabled.
- Unstage empty and renamed files from the stage view.
- SHA-256 repositories, and repositories without commits.
- `j`, `k` and `q` work in the options menu.
- New options `show-loading`, `terminal-title` and `diff-file-line-number`, the `--describe`
  argument and the `TIGRC_EXTRA` environment variable.

The usage is otherwise that of tig: see the [manual](doc/manual.adoc) and
[tigrc(5)](doc/tigrc.5.adoc).

## Configuration

tig-rs reads your tig configuration, `~/.tigrc` or `~/.config/tig/config`, and then
`~/.config/tig-rs/config`, which has the same syntax and takes precedence. The original tig does
not read the second file, so it is the place for options that only tig-rs knows (tig warns about
them) and for everything that should differ between the two:

```
set history-reader = builtin
set diff-file-line-number = yes
```

If `XDG_CONFIG_HOME` is set, it replaces `~/.config`. `TIGRC_EXTRA` names another file to read
instead of `~/.config/tig-rs/config`; an empty value turns it off. To leave out your tig
configuration, run tig-rs with an empty `TIGRC_USER`.

## Performance

Loading the complete history of the Linux kernel (1.5 million commits):

| | First commit shown | Loaded | Memory of the tool | Including git |
|---|---:|---:|---:|---:|
| tig | 13.8 s | 261.7 s | 2391 MB | 4333 MB |
| **tig-rs** | 13.9 s | 27.2 s | 308 MB | 2250 MB |
| lazygit | 14.3 s | 20.7 s | 698 MB | 2641 MB |
| gitui (has no commit graph) | 0.17 s | 20.0 s | 120 MB | 120 MB |
| **tig-rs** without commit graph | 0.03 s | 17.3 s | 214 MB | 607 MB |

[bench/TUI-COMPARISON.md](bench/TUI-COMPARISON.md) has the method, smaller repositories and
what the numbers do not cover. Three settings in
[`~/.config/tig-rs/config`](#configuration) help in large repositories:

- `set commit-graph-cache = yes` shows the first commits at once, see below.
- `set history-reader = builtin` loads the history in half the time, see below.
- `set main-view-commit-title-graph = no` turns the drawing of the commit graph off.

## Reading the history without git log

```
set history-reader = builtin
```

With this in `~/.config/tig-rs/config`, tig-rs reads the commits for the main view itself, in
several threads, instead of running `git log`. It can be combined with the commit-graph cache
below. In the Linux kernel's repository:

| | first commit | all commits | memory with git |
|---|---:|---:|---:|
| default | 13.2 s | 23.1 s | 2275 MB |
| `history-reader` | 1.8 s | 10.9 s | 425 MB |
| `commit-graph-cache` | 0.04 s | 16.9 s | 601 MB |
| both | 0.04 s | 9.3 s | 334 MB |

- It is new, so the default is still `git`. What it shows has to be the same as with git, which
  [its tests](test/history-reader/README.adoc) check in detail. Please report any difference.
- It is used for the history of `HEAD` with the commit graph. Git still does everything else:
  other revisions, paths and filters, the view without the graph, and repositories with notes,
  replaced objects, a shallow history, SHA-256, or settings such as `log.showSignature`.
- If something goes wrong while reading, tig-rs loads the history again with git.

## Commit-graph cache

To draw the graph, git has to read the whole history before tig-rs can show anything, unless the
repository has a [commit-graph](https://git-scm.com/docs/git-commit-graph), an index that
`git clone` does not create. Let tig-rs keep one for you, with this in
`~/.config/tig-rs/config`:

```
set commit-graph-cache = yes
```

In the Linux kernel's repository the first commit then appears after 0.05 instead of 16 seconds,
and everything is loaded after 21 instead of 28 seconds.

- It is off by default. It applies to repositories with at least 10,000 commits that have no
  commit-graph of their own.
- The cache is written in the background after the main view has loaded, and used from the next
  start on. For the kernel this takes about 17 seconds, 1.4 GB of memory and 88 MB of disk
  space; for a history of 80,000 commits less than a second and 5 MB. Later starts only add the
  new commits. If it takes more than 10 minutes, tig-rs gives up and tries again after a day.
- Nothing is written to the repository. `git commit-graph write --reachable` creates a
  commit-graph there instead, which speeds up git itself as well; tig-rs then uses that one.

### Clearing the cache

The files are in `$XDG_CACHE_HOME/tig-rs`, or `~/.cache/tig-rs` if that variable is not set.
They only hold what git can compute again, so you can delete them at any time, even while tig-rs
is running:

```sh
du -sh "${XDG_CACHE_HOME:-$HOME/.cache}"/tig-rs/commit-graphs/*   # size per repository
rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}"/tig-rs/commit-graphs/linux-*   # one repository
rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}/tig-rs"   # everything
```

To stop using the cache, also remove the option from your configuration; otherwise tig-rs
creates it again.

The cache of a repository that you delete or move stays behind. On systems with systemd, this
removes what has not been used for 90 days:

```sh
mkdir -p ~/.config/user-tmpfiles.d
echo 'e %C/tig-rs/commit-graphs - - - 90d' > ~/.config/user-tmpfiles.d/tig-rs.conf
systemctl --user enable --now systemd-tmpfiles-clean.timer
```

The directory has a [`CACHEDIR.TAG`](https://bford.info/cachedir/), with which backup tools can
skip it, such as `tar --exclude-caches`.

## Development

```sh
cargo build --release
./run-tests.sh          # upstream's test suite plus tests for the changes
cargo test --release
```

With [just](https://just.systems), `just test` does all of this and tests the prompts in tmux,
`just check` runs what CI checks except for the release archives, and `just install` builds the
working tree and installs it to `~/.local/bin`; `just install-alias` also links `tig` to it.
`just lint` runs the static checks; [mise](https://mise.jdx.dev) installs the tools for it with
`mise install`. `just` alone lists the other recipes.

The tests need the `en_US.UTF-8` locale and the time zone database (`tzdata`).
[PORTING.md](PORTING.md) describes how the port is organised. `bench/run-bench.sh` compares its
speed and memory use with those of the C version, `bench/compare-tuis.py` with other terminal
UIs for Git.

The pages of [the wiki](https://qq88976321.github.io/tig-rs/) are in `wiki/`; a push to `master` publishes them.
`just wiki-serve` shows them at <http://localhost:8000>, built with [Zensical](https://zensical.org) by [uv](https://docs.astral.sh/uv/).
`just wiki-screens` takes their screenshots again, after a change to what tig-rs draws; it needs
`apt install xterm xvfb ffmpeg tmux`.

`rust-toolchain.toml` sets the version of Rust for development, CI and the releases; `rustup`
installs it by itself.

To release, set the version in `Cargo.toml`, `Cargo.lock` and `fuzz/Cargo.lock`, wait for CI to
pass on `master`, then push a matching `vX.Y.Z` tag. The tag builds and publishes the archives.

## License and credits

tig-rs is free software under the [GNU General Public License](COPYING), version 2 or
later, like tig itself. [NOTICE](NOTICE) lists the copyright holders and third-party code.

tig is written by Jonas Fonseca and its
[contributors](https://github.com/jonas/tig/graphs/contributors). These upstream pull
requests were ported to tig-rs or used as a reference:

| Author | Pull requests |
|---|---|
| [@casabiancayadav](https://github.com/casabiancayadav) | [#1477](https://github.com/jonas/tig/pull/1477) |
| [@christarazi](https://github.com/christarazi) | [#1461](https://github.com/jonas/tig/pull/1461) |
| [@iam-TJ](https://github.com/iam-TJ) | [#1436](https://github.com/jonas/tig/pull/1436) |
| [@ilyagr](https://github.com/ilyagr) | [#1316](https://github.com/jonas/tig/pull/1316), [#1373](https://github.com/jonas/tig/pull/1373) |
| [@koutcher](https://github.com/koutcher) | [#1302](https://github.com/jonas/tig/pull/1302) |
| [@liangkarl](https://github.com/liangkarl) | [#1378](https://github.com/jonas/tig/pull/1378), [#1445](https://github.com/jonas/tig/pull/1445) |
| [@proski](https://github.com/proski) | [#985](https://github.com/jonas/tig/pull/985) |
| [@psprint](https://github.com/psprint) | [#970](https://github.com/jonas/tig/pull/970) |
| [@Rafflesiaceae](https://github.com/Rafflesiaceae) | [#1466](https://github.com/jonas/tig/pull/1466) |
| [@RealThanhNguyxn](https://github.com/RealThanhNguyxn) | [#1479](https://github.com/jonas/tig/pull/1479) |
| [@sim590](https://github.com/sim590) | [#1431](https://github.com/jonas/tig/pull/1431) |
| [@stevenyvr987](https://github.com/stevenyvr987) | [#926](https://github.com/jonas/tig/pull/926), [#945](https://github.com/jonas/tig/pull/945) |
