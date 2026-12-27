#!/bin/sh
# Run the upstream tig test suite against a tig binary.
#   ./run-tests.sh                 # all tests against target/release
#   ./run-tests.sh test/main       # one directory
#   ./run-tests.sh test/main/default-test ...
#   TIG_BIN_DIR=/path/to/dir ./run-tests.sh   # test another build (e.g. upstream C tig's src/)
# Needs a controlling tty; when none is available it re-executes itself under script(1).
# Each test has its own directory below test/tmp; a run without arguments clears all of them first.
set -u
root="$(cd "$(dirname "$0")" && pwd -P)"
if ! (: </dev/tty) 2>/dev/null; then
	q=""; for a in "$@"; do q="$q '$a'"; done
	command="TIG_BIN_DIR='${TIG_BIN_DIR:-}' '$0' $q"
	# The one of the BSDs and macOS has other arguments than the one of util-linux.
	if script --version >/dev/null 2>&1; then exec script -qfec "$command" /dev/null; fi
	exec script -q /dev/null sh -c "$command"
fi
bin="${TIG_BIN_DIR:-$root/target/release}"
# The tests call `tig`, also to run them against upstream's.
if [ -e "$bin/tig-rs" ]; then
	mkdir -p "$bin/as-tig"
	[ -e "$bin/as-tig/tig" ] || ln -s ../tig-rs "$bin/as-tig/tig" 2>/dev/null || true
	bin="$bin/as-tig:$bin"
fi
export PATH="$root/test/tools:$bin:$PATH"
export MAKE_TEST_OPTS="${MAKE_TEST_OPTS:-}"
cd "$root"
if [ "$#" -eq 0 ]; then
	rm -rf test/tmp
	tests="$(find test -type f -name '*-test' | sort)"
else
	tests=""
	for arg in "$@"; do
		if [ -d "$arg" ]; then tests="$tests $(find "$arg" -type f -name '*-test' | sort)"; else tests="$tests $arg"; fi
	done
fi
for t in $tests; do
	printf '      TEST  %s\n' "$t"
	rm -rf "test/tmp/${t#test/}"
	sh "$t"
done
test/tools/show-results.sh
