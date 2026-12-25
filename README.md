# tig-rs

[![CI](https://github.com/qq88976321/tig-rs/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/qq88976321/tig-rs/actions/workflows/ci.yml)

A Rust port of [tig](https://github.com/jonas/tig), the text-mode interface for Git.

It is based on upstream commit `fb7835f` (2.6.1-27) and keeps tig's command line, key
bindings and `~/.tigrc`. On top of that it fixes a number of upstream bugs and includes
several pull requests that upstream has not merged. This is an independent project, not
an official tig release.

## Install

Linux x86_64 with glibc 2.28 or newer:

```sh
curl -fsSL https://raw.githubusercontent.com/qq88976321/tig-rs/master/install.sh | sh
```

The script picks the build for your glibc, verifies its checksum and installs `tig-rs` to
`~/.local/bin`. No root access or Rust toolchain is needed.

| Build | For glibc | Examples |
|---|---|---|
| `glibc2.36` | 2.36 and newer | Debian 12+, Ubuntu 24.04+, Fedora, Arch Linux |
| `glibc2.28` | 2.28 to 2.35 | Ubuntu 20.04 and 22.04, RHEL 8 and 9 and their rebuilds |

At run time tig-rs needs `git` and the ncurses 6 wide character library (`libncursesw6` on
Debian and Ubuntu, `ncurses-libs` on Fedora and RHEL), which most systems already have.

Options are passed as environment variables to `sh`:

| Variable | Meaning | Default |
|---|---|---|
| `TIG_RS_VERSION` | Release to install, such as `v0.1.0` | latest release |
| `TIG_RS_INSTALL_DIR` | Target directory | `~/.local/bin` |

```sh
curl -fsSL https://raw.githubusercontent.com/qq88976321/tig-rs/master/install.sh |
  TIG_RS_VERSION=v0.1.0 TIG_RS_INSTALL_DIR="$HOME/bin" sh
```

The program is called `tig-rs`, so it does not get in the way of an installed `tig`. Both read
`~/.tigrc`, and tig-rs also has [a file of its own](#configuration). To run it as `tig`, add
`alias tig=tig-rs` to your shell's configuration. To uninstall, delete the installed `tig-rs`
file.

macOS, other CPU architectures and musl-based systems such as Alpine are not supported.

## Build from source

You need Rust 1.90 or newer, a C compiler and the ncurses headers
(`apt install build-essential libncurses-dev git` on Debian and Ubuntu):

```sh
SYSCONFDIR=/etc cargo install --git https://github.com/qq88976321/tig-rs --locked --bin tig-rs tig-rs
```

These environment variables matter at build time:

| Variable | Effect |
|---|---|
| `SYSCONFDIR` | Directory of the system-wide `tigrc`. Defaults to `$HOME/etc` of the building user, as in upstream's Makefile. |
| `TIG_NO_RELR=1` | Required if the binary is to run on glibc older than 2.36. |

## Differences from upstream

[NEWS-rs.md](NEWS-rs.md) has the full list. Some highlights:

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
what the numbers do not cover. Two settings help in large repositories:

- `git commit-graph write --reachable`, once per repository, lets git deliver the first commits
  much sooner.
- `set main-view-commit-title-graph = no` in `~/.tigrc` turns the commit graph off.

## Development

```sh
cargo build --release
./run-tests.sh          # upstream's test suite plus tests for the changes
cargo test --release
```

With [just](https://just.systems), `just test` does all of this, and `just install` builds the
working tree and installs it to `~/.local/bin`; `just install-alias` also links `tig` to it.
`just` alone lists the other recipes.

The tests need the `en_US.UTF-8` locale and the time zone database (`tzdata`).
[PORTING.md](PORTING.md) describes how the port is organised. `bench/run-bench.sh` compares its
speed and memory use with those of the C version, `bench/compare-tuis.py` with other terminal
UIs for Git.

To release, set the version in `Cargo.toml` and `Cargo.lock`, wait for CI to pass on
`master`, then push a matching `vX.Y.Z` tag. The tag builds and publishes the archives.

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
