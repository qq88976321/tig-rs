#!/bin/sh
# Benchmark a tig binary on a set of scripted scenarios.
#   bench/run-bench.sh <label> <path-to-tig> [runs] [scenario-filter-regex]
# Prints one TSV line per run:  label scenario wall cpu user sys rss_kb exit
# Compare two result files with bench/compare.sh.
# BENCH_REPO: a large git checkout (default /home/user/upstream/bench-git = git.git).
set -u
label="$1"; tig="$2"; runs="${3:-3}"; filter="${4:-.}"
here="$(cd "$(dirname "$0")" && pwd -P)"
repo="${BENCH_REPO:-/home/user/upstream/bench-git}"
work="${BENCH_TMP:-/tmp/tig-bench-$$}"
mkdir -p "$work/home"
[ -x "$here/measure" ] || gcc -O2 -o "$here/measure" "$here/measure.c" || exit 1

export LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 TERM=xterm-256color LINES=50 COLUMNS=160
export HOME="$work/home" TIGRC_SYSTEM= TZ=UTC PAGER=cat EDITOR=true
unset TIGRC TIGRC_USER TIGRC_EXTRA XDG_CONFIG_HOME TIG_TRACE GIT_DIR GIT_WORK_TREE

rep() { i=0; while [ "$i" -lt "$1" ]; do printf '%s\n' "$2"; i=$((i+1)); done; }

# scenario <name> <dir> <stdin-file-or-> <script-text> [tig args...]
scenario() {
	name="$1"; dir="$2"; stdin="$3"; steps="$4"; shift 4
	printf '%s\n' "$name" | grep -Eq "$filter" || return 0
	printf '%s\n:quit\n' "$steps" > "$work/script"
	args=""; for a in "$@"; do args="$args '$a'"; done
	in="</dev/tty"; [ "$stdin" != "-" ] && in="<'$stdin'"
	n=0
	while [ "$n" -lt "$runs" ]; do
		( cd "$dir" && export TIGRC_USER="${TIGRC:-}" && { [ -n "$TIGRC_USER" ] || unset TIGRC_USER; } && TIG_SCRIPT="$work/script" script -qfec \
			"'$here/measure' '$label	$name' '$tig' $args $in 3>>'$work/out.tsv' 2>/dev/null" /dev/null >/dev/null 2>&1 )
		n=$((n+1))
	done
}

: > "$work/out.tsv"

# Tiny repository: start-up cost.
if [ ! -d "$work/tiny/.git" ]; then
	git init -q "$work/tiny" && ( cd "$work/tiny" && git config user.email b@example.com && git config user.name bench &&
		echo a > a && git add a && git commit -qm one )
fi
[ -s "$work/logp" ] || ( cd "$repo" && git log -p -n 6000 --no-color > "$work/logp" )

# Optional per-scenario user tigrc: set TIGRC before calling scenario.
printf 'set main-view = line-number:no,interval=5 id:no date:default author:full commit-title:yes,graph=no,refs,overflow=no\n' > "$work/nograph.tigrc"

scenario startup-tiny   "$work/tiny" - ""
scenario help           "$work/tiny" - "$(printf ':view-help\n:move-last-line')"
scenario main           "$repo" - ""
scenario main-all       "$repo" - "" --all
TIGRC="$work/nograph.tigrc" scenario main-nograph "$repo" - ""
scenario main-scroll    "$repo" - "$(rep 1500 ':move-page-down'; rep 1500 ':move-page-up'; echo ':move-last-line'; rep 1000 ':move-up')" -n 8000
scenario main-search    "$repo" - "$(printf ':search zzzznomatchzzzz\n:move-last-line')"
scenario log            "$repo" - ":move-last-line" log -n 1500
scenario diff-big       "$repo" - "$(echo ':move-last-line'; rep 300 ':move-page-up')" show v2.40.0..v2.41.0
scenario pager-stdin    "$repo" "$work/logp" "$(echo ':move-last-line'; rep 300 ':move-page-up')"
scenario blame          "$repo" - ":move-last-line" blame Makefile
scenario tree           "$repo" - "$(printf ':view-tree\n:move-last-line')" -n 1
scenario refs           "$repo" - ":move-last-line" refs
scenario grep           "$repo" - ":move-last-line" grep -e the
scenario status         "$repo" - "" status

cat "$work/out.tsv"
[ -n "${BENCH_TMP:-}" ] || rm -rf "$work"
