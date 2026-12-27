#!/bin/sh
# Build the release archive dist/tig-rs-<architecture>-<system>.tar.gz for the architecture that
# this runs on.  The systems:
#   linux-glibc2.28, linux-glibc2.36   as root in a container of AlmaLinux 8:
#     docker run --rm -v "$PWD:/src" -w /src almalinux:8 tools/build-release.sh linux-glibc2.28
#   linux-musl                         as root in a container of Alpine; runs on any Linux:
#     docker run --rm -v "$PWD:/src" -w /src alpine:3.22 tools/build-release.sh linux-musl
#   macos                              on macOS, with rustup and the command line tools
#
# AlmaLinux 8 has the oldest glibc that is supported, and its ncurses has no symbol versions.  A
# binary linked against Debian's versioned ncurses makes the loader print "no version information
# available" at every start on Fedora.  The others are linked statically to an ncurses that looks
# for terminal descriptions where the distributions have them.
set -eu

system=$1
architecture=$(uname -m | sed 's/^arm64$/aarch64/')
rust_version=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fetch() { curl --retry 5 --proto '=https' --tlsv1.2 -fsSL "$@"; }

install_rust() {
	export CARGO_HOME=/opt/cargo RUSTUP_HOME=/opt/rustup
	fetch https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "$rust_version"
	PATH=$CARGO_HOME/bin:$PATH
}

# Sets TIG_NCURSES_DIR.
build_ncurses() {
	version=6.6
	checksum=355b4cbbed880b0381a04c46617b7656e362585d52e9cf84a67e2009b749ff11
	fetch -o "$work/ncurses.tar.gz" "https://ftp.gnu.org/gnu/ncurses/ncurses-$version.tar.gz"
	echo "$checksum  $work/ncurses.tar.gz" | $sha256 -c - >/dev/null
	tar -xzf "$work/ncurses.tar.gz" -C "$work"
	export TIG_NCURSES_DIR="$work/ncurses"
	(
		cd "$work/ncurses-$version"
		./configure --prefix="$TIG_NCURSES_DIR" --enable-widec --without-shared --without-debug --without-cxx-binding --without-ada \
			--without-progs --without-tests --without-manpages --disable-db-install --with-default-terminfo-dir=/usr/share/terminfo \
			--with-terminfo-dirs=/etc/terminfo:/lib/terminfo:/usr/share/terminfo:/usr/lib/terminfo:/usr/local/share/terminfo:/opt/homebrew/share/terminfo
		make -j4 libs
		make install.libs install.includes
	) >"$work/ncurses.log" 2>&1 || { tail -n 40 "$work/ncurses.log" >&2; exit 1; }
}

sha256=sha256sum
case $system in
linux-glibc2.28 | linux-glibc2.36)
	[ "$system" = linux-glibc2.36 ] || export TIG_NO_RELR=1 # the loader of 2.36 is the first that understands them
	if [ "$architecture $system" = "aarch64 linux-glibc2.36" ]; then
		echo "build.rs has nothing special for glibc 2.36 on aarch64" >&2
		exit 1
	fi
	dnf -y -q install gcc ncurses-devel binutils tar gzip
	install_rust ;;
linux-musl)
	apk add -q build-base curl tar
	install_rust
	build_ncurses ;;
macos)
	# The oldest macOS for Apple silicon.
	export MACOSX_DEPLOYMENT_TARGET=11.0
	sha256='shasum -a 256'
	export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
	build_ncurses ;;
*) echo "unknown system: $system" >&2; exit 1 ;;
esac

export CARGO_TARGET_DIR="$work/target" SYSCONFDIR=/etc
cargo build --release --locked --bin tig-rs
binary=$CARGO_TARGET_DIR/release/tig-rs

# What the binary needs at run time has to be what the archive promises.
fail() { echo "$system: $*" >&2; exit 1; }
case $system in
linux-glibc*)
	if readelf -V "$binary" | grep -q GLIBC_ABI_DT_RELR; then relr=yes; else relr=no; fi
	case "$system $relr" in
	"linux-glibc2.28 no" | "linux-glibc2.36 yes") ;;
	*) fail "unexpected RELR relocations: $relr" ;;
	esac ;;
linux-musl)
	if readelf -d "$binary" | grep NEEDED; then fail "not linked statically"; fi ;;
macos)
	if otool -L "$binary" | tail -n +2 | grep -v '^[[:space:]]*/usr/lib/'; then fail "needs libraries that macOS does not have"; fi ;;
esac

name=tig-rs-$architecture-$system
stage=$work/stage/$name
mkdir -p "$stage" dist
cp "$binary" COPYING NOTICE NEWS-rs.md README.md "$stage"
cp -R LICENSES "$stage"
# The crates and the standard library are linked statically: their licenses go along.
cargo tree --locked --prefix none --edges normal --format '{p}' | sed -n '/^tig-rs /d; s/^\([^ ]*\) v\([^ ]*\).*/\1-\2/p' | sort -u >"$work/crates"
while read -r crate; do
	mkdir "$stage/LICENSES/$crate"
	# None of them is licensed under the Apache License alone, so its many copies are left out.
	find "$CARGO_HOME"/registry/src/*/"$crate" -maxdepth 1 \( -iname 'license*' -o -iname 'copying*' -o -iname 'unlicense*' -o -iname 'notice*' \) \
		! -iname '*apache*' -exec cp -R {} "$stage/LICENSES/$crate" \;
	if [ -z "$(ls "$stage/LICENSES/$crate")" ]; then
		echo "no license file in $crate" >&2
		exit 1
	fi
done <"$work/crates"
mkdir "$stage/LICENSES/rust-std"
fetch -o "$stage/LICENSES/rust-std/LICENSE-MIT" "https://raw.githubusercontent.com/rust-lang/rust/$rust_version/LICENSE-MIT"
if [ -n "${TIG_NCURSES_DIR:-}" ]; then
	mkdir "$stage/LICENSES/ncurses"
	cp "$work"/ncurses-*/COPYING "$stage/LICENSES/ncurses"
fi
if [ "$system" = linux-musl ]; then
	mkdir "$stage/LICENSES/musl"
	fetch -o "$stage/LICENSES/musl/COPYRIGHT" https://raw.githubusercontent.com/kraj/musl/v1.2.5/COPYRIGHT
fi
if [ "$system" = macos ]; then set -- --uid 0 --gid 0; else set -- --owner=0 --group=0; fi
tar -czf "dist/$name.tar.gz" "$@" -C "$work/stage" "$name"
echo "$name: $(wc -c <"$binary") bytes"
