# Entry points for tig-rs development.

# Read the system-wide tigrc from /etc like the released binaries do.
export SYSCONFDIR := env("SYSCONFDIR", "/etc")

install_dir := env("TIG_RS_INSTALL_DIR", home_directory() / ".local/bin")
installed_tig_rs := install_dir / "tig-rs"
tig_alias := install_dir / "tig"

# List available recipes.
default:
    @just --list

# Release build of all binaries.
build:
    cargo build --release --locked

# Run the working tree's tig-rs, e.g. `just run status`; starts in the calling directory.
[no-cd]
[positional-arguments]
run *args:
    @cargo build --release --locked --quiet --bin tig-rs --manifest-path '{{ justfile_directory() }}/Cargo.toml'
    @'{{ justfile_directory() }}/target/release/tig-rs' "$@"

# All tests.
test: test-unit test-screen test-terminal

# Unit tests and comparisons with recorded C output.
test-unit:
    cargo test --release --locked

# Screen tests; optionally only some, e.g. `just test-screen test/diff`.
[positional-arguments]
test-screen *tests: build
    ./run-tests.sh "$@"

# Type at the prompts in a terminal and check the cursor (needs tmux); e.g. `just test-terminal history`.
[positional-arguments]
test-terminal *words: build
    ./test/terminal/run "$@"

# Compare the built-in history reader with git; e.g. `just test-history-reader --full`.
[positional-arguments]
test-history-reader *args: build
    ./test/history-reader/run "$@"

# Static checks (`mise install` provides the tools).
lint: lint-shell lint-rust lint-dependencies

lint-shell:
    shellcheck install.sh tools/build-release.sh tools/smoke-test-install.sh .claude/skills/verify-tig-rs/tig-session

lint-rust:
    cargo clippy --locked --all-targets -- -D warnings
    cargo clippy --locked --manifest-path fuzz/Cargo.toml -- -D warnings

# Known vulnerabilities, licenses and sources of the crates; downloads the advisory database.
lint-dependencies:
    cargo deny --locked check

# The compiler that `just fuzz` and `just miri` need; it is not used for anything else.
nightly := "nightly-2026-12-27"

# Look for input that breaks the parsers, in all targets at once (needs cargo-fuzz).
fuzz seconds="60":
    #!/bin/sh
    set -u
    # libFuzzer would take 0, or what is not a number, for no limit.
    case "{{ seconds }}" in
    '' | 0* | *[!0-9]*) echo 'usage: just fuzz [seconds]' >&2; exit 2 ;;
    esac
    rustup toolchain install {{ nightly }} --profile minimal --no-self-update >/dev/null || exit 1
    cd fuzz || exit 1
    # The prebuilt cargo-fuzz would build for musl, for which there is no ncurses.
    host=x86_64-unknown-linux-gnu
    cargo +{{ nightly }} fuzz build --target "$host" || exit 1
    running=
    trap 'for entry in $running; do kill "${entry%%:*}"; done 2>/dev/null; exit 1' HUP INT TERM
    for target in $(cargo +{{ nightly }} fuzz list); do
        mkdir -p "corpus/$target" "artifacts/$target"
        # Names and ids are kept for the rest of the program on purpose, so there are always leaks.
        ASAN_OPTIONS=detect_leaks=0:detect_odr_violation=0 "target/$host/release/$target" "corpus/$target" "seeds/$target" \
            -artifact_prefix="artifacts/$target/" -max_total_time={{ seconds }} -max_len=600 -timeout=10 >"artifacts/$target.log" 2>&1 &
        running="$running $!:$target"
    done
    status=0
    for entry in $running; do
        if wait "${entry%%:*}"; then
            echo "${entry#*:}: nothing found"
        else
            status=1
            echo "${entry#*:}: FAILED"
            grep -a -A 3 'panicked\|ERROR' "artifacts/${entry#*:}.log" | head -n 12
            grep -a 'Test unit' "artifacts/${entry#*:}.log"
        fi
    done
    exit "$status"

# Run the unit tests in an interpreter that finds undefined behaviour; takes some minutes.
miri filter="":
    rustup toolchain install {{ nightly }} --profile minimal --no-self-update -c miri -c rust-src
    MIRIFLAGS="-Zmiri-disable-isolation -Zmiri-permissive-provenance -Zmiri-ignore-leaks" cargo +{{ nightly }} miri test --locked --lib {{ filter }}

zensical := "uvx zensical@0.1.7"

# Build the wiki in wiki/site (needs uv).
wiki:
    cd wiki && {{ zensical }} build --strict

# Show the wiki at http://localhost:8000 and update it while its pages are edited (needs uv).
wiki-serve:
    cd wiki && {{ zensical }} serve

# Take the screenshots in the wiki again (needs xterm, Xvfb, ffmpeg, tmux and Git 2.54); optionally only some, e.g. `just wiki-screens confirm`.
[positional-arguments]
wiki-screens *names: build
    ./wiki/make-screens "$@"

# What CI checks on every push, except for the release archives.
check: lint test test-history-reader

# Build and install tig-rs to ~/.local/bin (or $TIG_RS_INSTALL_DIR).
install:
    #!/bin/sh
    set -eu
    cargo build --release --locked --bin tig-rs
    mkdir -p '{{ install_dir }}'
    # Renamed into place, so that a running tig-rs is not overwritten.
    install -m 755 target/release/tig-rs '{{ installed_tig_rs }}.new'
    mv -f '{{ installed_tig_rs }}.new' '{{ installed_tig_rs }}'
    printf 'Installed %s\n' '{{ installed_tig_rs }}'
    '{{ installed_tig_rs }}' --version
    found=$(command -v tig-rs || true)
    if [ "$found" != '{{ installed_tig_rs }}' ]; then
        printf 'Note: "tig-rs" currently runs %s; put %s first in PATH.\n' "${found:-nothing}" '{{ install_dir }}'
    fi

# Also make `tig` run tig-rs, with a link next to it; refuses to replace a program.
install-alias: install
    #!/bin/sh
    set -eu
    if [ -e '{{ tig_alias }}' ] && [ ! -L '{{ tig_alias }}' ]; then
        printf '%s exists and is not a link; delete it first if you do not need it\n' '{{ tig_alias }}' >&2
        exit 1
    fi
    ln -sfn tig-rs '{{ tig_alias }}'
    printf 'Linked %s\n' '{{ tig_alias }}'

# Remove what `just install` and `just install-alias` installed.
uninstall:
    rm -f '{{ installed_tig_rs }}'
    if [ "$(readlink '{{ tig_alias }}')" = tig-rs ]; then rm '{{ tig_alias }}'; fi

# Build a release archive in dist/ (needs docker); system: linux-glibc2.36, linux-glibc2.28 or linux-musl.
dist system="linux-glibc2.36":
    docker run --rm -v "$PWD:/src" -w /src {{ if system == "linux-musl" { "alpine:3.22" } else { "almalinux:8" } }} tools/build-release.sh {{ system }}
    docker run --rm -v "$PWD/dist:/dist" -w /dist almalinux:8 sh -c 'sha256sum -- *.tar.gz > SHA256SUMS'

# Install the archives in dist/ on a pristine distribution and try them (needs docker).
smoke-test image="debian:12":
    docker run --rm -v "$PWD:/src:ro" {{ image }} /src/tools/smoke-test-install.sh

# Remove build and test output.
clean:
    cargo clean
    rm -rf fuzz/target fuzz/corpus fuzz/artifacts
    rm -rf test/tmp
    rm -rf wiki/.cache wiki/site
