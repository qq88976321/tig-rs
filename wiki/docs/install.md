# Install

On Linux (x86_64 and aarch64) and on macOS with Apple silicon:

```sh
curl -fsSL https://raw.githubusercontent.com/qq88976321/tig-rs/master/install.sh | sh
```

The script picks the build for your system, verifies its checksum and installs `tig-rs` to
`~/.local/bin`. It needs neither root access nor a Rust toolchain. At run time tig-rs needs `git` and,
on systems with glibc 2.28 or newer, the ncurses 6 wide character library, which most of them already
have. On Alpine it needs the package `ncurses-terminfo-base`.

To install a certain version, or to another directory:

```sh
curl -fsSL https://raw.githubusercontent.com/qq88976321/tig-rs/master/install.sh |
  TIG_RS_VERSION=v0.2.0 TIG_RS_INSTALL_DIR="$HOME/bin" sh
```

Macs with Intel processors and other systems, such as FreeBSD, are not supported.

## Next to tig

The program is called `tig-rs`, so both can be installed. To run tig-rs as `tig`, add this to your
shell's configuration:

```sh
alias tig=tig-rs
```

## Versions

| Version | What it is |
|---|---|
| 0.1.0 | The port: behaves like upstream's tig, apart from its name and [a configuration file of its own](configuration.md) |
| 0.2.0 | Everything else on these pages |

## From source

The [README](https://github.com/qq88976321/tig-rs/blob/master/README.md#build-from-source) has the requirements and the options of the build.

```sh
SYSCONFDIR=/etc cargo install --git https://github.com/qq88976321/tig-rs --locked --bin tig-rs tig-rs
```
