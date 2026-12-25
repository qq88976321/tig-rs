#!/bin/sh
# Install the archives in dist/ with install.sh on a pristine distribution and check that tig-rs
# draws a commit.  Runs as root in a container:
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
fi

export HOME=/tmp/home TIG_RS_BASE_URL=file:///src/dist
mkdir -p "$HOME"
# Read from standard input, like the documented curl | sh.
sh </src/install.sh
PATH=$HOME/.local/bin:$PATH

tig-rs --version >/tmp/version 2>&1
cat /tmp/version
if grep -q 'no version information' /tmp/version; then
	echo "the loader complains about a library" >&2
	exit 1
fi

git init -q /tmp/repo
cd /tmp/repo
git -c user.name=Smoke -c user.email=smoke@example.com commit -q --allow-empty -m 'Smoke test commit'
printf ':save-display /tmp/screen\n:quit\n' >/tmp/steps
TERM=xterm TIG_SCRIPT=/tmp/steps timeout 20 script -qec 'stty cols 80 rows 24; tig-rs' /dev/null </dev/null >/dev/null
grep 'Smoke test commit' /tmp/screen
