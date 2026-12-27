#!/bin/sh
# Build the release archive dist/tig-rs-x86_64-linux-<variant>.tar.gz for the variant glibc2.28 or
# glibc2.36.  Runs as root in a container:
#   docker run --rm -v "$PWD:/src" -w /src almalinux:8 tools/build-release.sh glibc2.28
#
# Both variants are built on AlmaLinux 8: its glibc is the oldest supported one, and its ncurses
# has no symbol versions.  A binary linked against Debian's versioned ncurses makes the loader
# print "no version information available" at every start on Fedora.
set -eu

variant=$1
rust_version=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)

case $variant in
glibc2.28) export TIG_NO_RELR=1 ;;
glibc2.36) ;; # the first glibc whose loader understands RELR relocations
*) echo "unknown variant: $variant" >&2; exit 1 ;;
esac

dnf -y -q install gcc ncurses-devel binutils tar gzip
export CARGO_HOME=/opt/cargo RUSTUP_HOME=/opt/rustup CARGO_TARGET_DIR=/tmp/target SYSCONFDIR=/etc
curl --retry 5 --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "$rust_version"
PATH=$CARGO_HOME/bin:$PATH
cargo build --release --locked --bin tig-rs
binary=$CARGO_TARGET_DIR/release/tig-rs

if readelf -V "$binary" | grep -q GLIBC_ABI_DT_RELR; then relr=yes; else relr=no; fi
if [ "$variant $relr" != "glibc2.28 no" ] && [ "$variant $relr" != "glibc2.36 yes" ]; then
	echo "unexpected RELR relocations in $variant: $relr" >&2
	exit 1
fi

name=tig-rs-x86_64-linux-$variant
stage=/tmp/stage/$name
mkdir -p "$stage" dist
cp "$binary" COPYING NOTICE NEWS-rs.md README.md "$stage"
cp -R LICENSES "$stage"
# The crates and the standard library are linked statically: their licenses go along.
cargo tree --locked --prefix none --edges normal --format '{p}' | sed -n '/^tig-rs /d; s/^\([^ ]*\) v\([^ ]*\).*/\1-\2/p' | sort -u >/tmp/crates
while read -r crate; do
	mkdir "$stage/LICENSES/$crate"
	# None of them is licensed under the Apache License alone, so its many copies are left out.
	find "$CARGO_HOME"/registry/src/*/"$crate" -maxdepth 1 \( -iname 'license*' -o -iname 'copying*' -o -iname 'unlicense*' -o -iname 'notice*' \) \
		! -iname '*apache*' -exec cp -R {} "$stage/LICENSES/$crate" \;
	if [ -z "$(ls "$stage/LICENSES/$crate")" ]; then
		echo "no license file in $crate" >&2
		exit 1
	fi
done </tmp/crates
mkdir "$stage/LICENSES/rust-std"
curl --retry 5 --proto '=https' -fsSL -o "$stage/LICENSES/rust-std/LICENSE-MIT" "https://raw.githubusercontent.com/rust-lang/rust/$rust_version/LICENSE-MIT"
tar -czf "dist/$name.tar.gz" --owner=0 --group=0 -C /tmp/stage "$name"
echo "$name: RELR $relr, $(stat -c %s "$binary") bytes"
