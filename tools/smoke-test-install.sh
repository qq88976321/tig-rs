#!/bin/sh
# Install the archives in dist/ with install.sh on a pristine system and check that tig-rs draws a
# commit.  Runs on macOS, or as root in a container:
#   docker run --rm -v "$PWD:/src:ro" debian:12 /src/tools/smoke-test-install.sh
set -eu

if command -v apt-get >/dev/null; then
	apt-get -qq update
	apt-get -qq install -y --no-install-recommends git curl ca-certificates libncursesw6 >/dev/null
elif command -v dnf >/dev/null; then
	dnf -y -q install git ncurses-libs tar gzip util-linux >/dev/null
	command -v script >/dev/null || dnf -y -q install /usr/bin/script >/dev/null
elif command -v pacman >/dev/null; then
	pacman -Sy --noconfirm --needed git ncurses >/dev/null
elif command -v apk >/dev/null; then
	# Only the last one is for the test.
	apk add -q git curl ncurses-terminfo-base util-linux-misc
fi

source=$(cd "$(dirname "$0")/.." && pwd -P)
work=$(mktemp -d)
export HOME="$work/home" TIG_RS_BASE_URL="file://$source/dist"
mkdir -p "$HOME"
# Read from standard input, like the documented curl | sh.
sh <"$source/install.sh"
PATH=$HOME/.local/bin:$PATH

tig-rs --version >"$work/version" 2>&1
cat "$work/version"
if grep -q 'no version information' "$work/version"; then
	echo "the loader complains about a library" >&2
	exit 1
fi

git init -q "$work/repo"
cd "$work/repo"
git -c user.name=Smoke -c user.email=smoke@example.com commit -q --allow-empty -m 'Smoke test commit'
printf ':save-display %s/screen\n:quit\n' "$work" >"$work/steps"
export TERM=xterm TIG_SCRIPT="$work/steps"
if [ "$(uname -s)" = Darwin ]; then
	script -q /dev/null sh -c 'stty cols 80 rows 24; tig-rs' </dev/null >/dev/null
else
	timeout 20 script -qec 'stty cols 80 rows 24; tig-rs' /dev/null </dev/null >/dev/null
fi
grep 'Smoke test commit' "$work/screen"
