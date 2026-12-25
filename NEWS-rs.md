# tig-rs news

## 0.1.0

First release: a port of upstream tig 2.6.1-27-gfb7835f to Rust. It behaves the same, with less
time and memory, except for:

- The program is called `tig-rs` instead of `tig`, also in its version, help and error messages, so that it can be installed next to upstream's tig. Configuration files and environment variables keep their names.
- tig-rs has a configuration file of its own, `$XDG_CONFIG_HOME/tig-rs/config` or `~/.config/tig-rs/config`. It is read after the system and user configuration that it shares with tig, so it can hold what should differ between the two.
- #970: new environment variable `TIGRC_EXTRA`: path of a configuration file to load instead of `~/.config/tig-rs/config`; if it is empty, none is loaded.
