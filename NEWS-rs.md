# tig-rs news

## 0.1.0

First release: a port of upstream tig 2.6.1-27-gfb7835f to Rust. It behaves the same, with less
time and memory, except for:

- The program is called `tig-rs` instead of `tig`, also in its version, help and error messages, so that it can be installed next to upstream's tig. Configuration files and environment variables keep their names.
