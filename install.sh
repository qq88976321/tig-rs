#!/bin/sh
# Install a prebuilt tig-rs binary:
#   curl -fsSL https://raw.githubusercontent.com/qq88976321/tig-rs/master/install.sh | sh
#
# Environment:
#   TIG_RS_VERSION      release to install, e.g. v0.2.0 (default: the latest release)
#   TIG_RS_INSTALL_DIR  target directory (default: ~/.local/bin)
#   TIG_RS_BASE_URL     where to fetch the archives from (default: the GitHub release)
set -eu

repo_url=https://github.com/qq88976321/tig-rs

die() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

fetch() {
	if has curl; then curl -fsSL -o "$2" "$1"
	elif has wget; then wget -qO "$2" "$1"
	else die "curl or wget is required"
	fi || die "cannot download $1"
}

glibc_version() {
	getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc \([0-9][0-9]*\.[0-9][0-9]*\).*/\1/p'
}

# Prints the newest prebuilt variant that runs on glibc $1.
variant_for_glibc() {
	major=${1%%.*}
	minor=${1#*.}
	if [ "$major" -ne 2 ] || [ "$minor" -lt 28 ]; then
		die "glibc $1 is too old, 2.28 or newer is required; build from source instead: $repo_url#build-from-source"
	elif [ "$minor" -ge 36 ]; then echo glibc2.36
	else echo glibc2.28
	fi
}

main() {
	platform="$(uname -s) $(uname -m)"
	[ "$platform" = "Linux x86_64" ] || die "no prebuilt binary for $platform, only for Linux x86_64"
	glibc=$(glibc_version)
	[ -n "$glibc" ] || die "glibc not found; musl based systems such as Alpine are not supported"
	variant=$(variant_for_glibc "$glibc")

	version=${TIG_RS_VERSION:-latest}
	if [ "$version" = latest ]; then release_url=$repo_url/releases/latest/download
	else release_url=$repo_url/releases/download/$version
	fi
	base_url=${TIG_RS_BASE_URL:-$release_url}
	install_dir=${TIG_RS_INSTALL_DIR:-${HOME:?}/.local/bin}
	archive=tig-rs-x86_64-linux-$variant.tar.gz

	has sha256sum || die "sha256sum is required"
	tmp=$(mktemp -d)
	trap 'rm -rf "$tmp"' EXIT
	trap 'exit 1' HUP INT TERM

	printf 'Downloading %s (%s, for glibc %s)\n' "$archive" "$version" "$glibc"
	fetch "$base_url/$archive" "$tmp/$archive"
	fetch "$base_url/SHA256SUMS" "$tmp/SHA256SUMS"
	(cd "$tmp" && grep "  $archive\$" SHA256SUMS | sha256sum -c - >/dev/null) || die "checksum mismatch for $archive"
	tar -xzf "$tmp/$archive" -C "$tmp" --strip-components=1

	if ! installed_version=$("$tmp/tig-rs" --version 2>&1); then
		printf '%s\n' "$installed_version" >&2
		die "the binary does not start; install the ncurses 6 wide character library (Debian/Ubuntu: libncursesw6, Fedora/RHEL: ncurses-libs)"
	fi
	mkdir -p "$install_dir"
	# Rename into place, so that a running tig-rs is not overwritten.
	cp "$tmp/tig-rs" "$install_dir/.tig-rs.new.$$"
	chmod 755 "$install_dir/.tig-rs.new.$$"
	mv -f "$install_dir/.tig-rs.new.$$" "$install_dir/tig-rs"

	printf 'Installed %s to %s\n' "$(printf '%s\n' "$installed_version" | head -n 1)" "$install_dir/tig-rs"
	has git || printf 'Note: tig-rs needs git, which was not found.\n'
	found=$(command -v tig-rs || true)
	if [ "$found" != "$install_dir/tig-rs" ]; then
		printf 'Note: "tig-rs" currently runs %s; put %s first in PATH to use this one.\n' "${found:-nothing}" "$install_dir"
	fi
}

# Called last, so that a partially downloaded script does nothing.
main
