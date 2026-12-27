#!/bin/sh
#
# Helpers for the screen tests of the history-reader option.  $HISTORY_READER replaces the reader.

reader="${HISTORY_READER:-$(cd "$base_dir/.." && pwd -P)/target/release/history-reader}"
if [ ! -x "$reader" ]; then
	test_skip "$reader does not exist yet"
	exit 0
fi

lib_dir="$base_dir/history-reader/lib"
real_git="$(command -v git)"
export HISTORY_READER_REAL_GIT="$real_git"
export GIT_CONFIG_NOSYSTEM=1

# Sets $python.  The one of the system comes first, as a version manager in PATH may need the home
# directory that the tests replace.
require_python()
{
	for python in /usr/bin/python3 "$(command -v python3 || :)"; do
		[ ! -x "$python" ] || return 0
	done
	test_skip "The test requires python3"
	exit 0
}

# Keeps the arguments of all calls in git-calls, those of the last `git log` for the main view one
# per line in main-view-arguments, and what `git log` and `git rev-list` print in git-output.*.
record_git()
{
	executable 'git' <<-EOF
	#!/bin/sh
	printf '%s\\n' "\$*" >> "$HOME/git-calls"
	case "\$1" in
	log|rev-list)
		case "\$*" in *'--pretty=format:commit %m'*)
			shift; printf '%s\\n' "\$@" > "$HOME/main-view-arguments"; set -- log "\$@" ;;
		esac
		"$real_git" "\$@" > "$HOME/git-output.\$\$"
		status=\$?
		cat "$HOME/git-output.\$\$"
		exit \$status ;;
	esac
	exec "$real_git" "\$@"
	EOF
}

forget_git_calls()
{
	rm -f -- "$HOME"/git-calls "$HOME"/main-view-arguments "$HOME"/git-output.*
}

# How often git has printed more than half of the history of $work_dir.
count_history_reads()
{
	half="$(($("$real_git" -C "$work_dir" rev-list --count HEAD 2> /dev/null || echo 0) / 2))"
	reads=0
	for output in "$HOME"/git-output.*; do
		[ -e "$output" ] || continue
		[ "$(grep -aEc '[0-9a-f]{40}' "$output")" -le "$half" ] || [ "$half" = 0 ] || reads="$((reads + 1))"
	done
	printf '%s\n' "$reads"
}

# The settings of $settings with the option set to $1, which is empty for the built-in value.  Tig
# only refreshes if asked to, as a refresh that it starts itself could be saved half finished.
use_reader()
{
	printf '%s\n' 'set refresh-mode = manual' "${settings:-}" > "$HOME/.tigrc"
	[ -z "$1" ] || printf 'set history-reader = %s\n' "$1" >> "$HOME/.tigrc"
}

# What is not committed has the time at which tig was started.  Next to another view its title can be
# cut off, but then the author still tells what it is.
without_time_of_changes()
{
	for screen in "$@"; do
		[ -e "$screen" ] || continue
		sed 's/^[0-9-]* [0-9:]* +0000 \(Not Committed Yet \)/\1/
			/ \(Untracked\|Unstaged\|Staged\) changes/ { s/[0-9][0-9]*//g; s/seconds/second/g; s/   */ /g; }' < "$screen" > screen-without-time
		mv -- screen-without-time "$screen"
	done
}

# compare_readers(name, script, [arguments, ...]): run the script without and with the option, on
# the same repository each time.  A `@` in the script becomes the name of the run, for files such
# as `:save-display @.screen` and `:save-view @.view`.  All of them have to be the same, and
# standard error has to be $expected_message, which is empty by default.
compare_readers()
{
	scenario="$1"; script="$2"; shift 2
	rm -rf -- original
	mv -- "${repository:-work-dir}" original

	for run in off on; do
		rm -rf -- "${repository:-work-dir}"
		cp -a original "${repository:-work-dir}"
		if [ "$run" = on ]; then use_reader builtin; else use_reader ''; fi
		forget_git_calls
		tig_script "$scenario-$run" "$(printf '%s\n' "$script" | sed "s/@/$scenario-$run/g")"
		test_tig "$@"
		for kept in git-calls main-view-arguments; do
			[ ! -e "$kept" ] || mv -- "$kept" "$scenario-$run.$kept"
		done
		without_time_of_changes "$scenario-$run"*.screen
		printf '%s' "${expected_message:-}" | assert_equals "$scenario-$run.stderr"
		count_history_reads > "$scenario-$run.history-reads"
	done

	for expected in "$scenario"-off*.screen "$scenario"-off*.view; do
		[ -e "$expected" ] || continue
		assert_equals "$scenario-on${expected#"$scenario-off"}" strict < "$expected"
	done
}

# What the reader makes of the arguments that tig has used without the option.
reader_status()
{
	set --
	while IFS= read -r argument; do set -- "$@" "$argument"; done < "$scenario-off.main-view-arguments"
	(cd "$work_dir" && "$reader" "$@" > /dev/null 2>&1) && echo 0 || echo $?
}

assert_served()
{
	echo 0 | assert_equals "$scenario-on.history-reads" strict "git has read the history with the option"
	echo 1 | assert_equals "$scenario-off.history-reads" strict "git has not read the history without the option"
}

# Whether the reader supports the case is its own decision, but then tig has to agree.
assert_like_reader()
{
	if [ "$(reader_status)" = 3 ]; then
		grep '^log ' < "$scenario-off.git-calls" > expected-calls || :
		grep '^log ' < "$scenario-on.git-calls" > "$scenario-on.log-calls" || :
		assert_equals "$scenario-on.log-calls" strict "the reader leaves this to git" < expected-calls
	fi
}

# create_history(directory, commits): branches and merges with a message and a file that changes.
create_history()
{
	git_config
	"$real_git" init -q -b main -- "$1"
	awk -v count="$2" 'BEGIN {
		for (i = 1; i <= count; i++) {
			side = i % 7 == 3 || i % 7 == 4
			body = "commit " i "\n\nMessage of " i "\n"
			printf "commit refs/heads/%s\nmark :%d\nauthor Author %d <a%d@example.net> %d +0200\n", side ? "side" : "main", i, i % 5, i % 5, 1000000000 + i * 4000
			printf "committer C O Mitter <c@example.net> %d +0000\ndata %d\n%s\n", 1000000000 + i * 4000, length(body), body
			if (i > 1 && i % 7 == 3) printf "from :%d\n", i - 1
			if (i > 5 && i % 7 == 6) printf "merge :%d\n", i - 2
			printf "M 100644 inline file%d\ndata 5\n%04d\n\n", i % 3, i
		}
	}' | "$real_git" -C "$1" fast-import --quiet
	"$real_git" -C "$1" reset -q --hard main
	"$real_git" -C "$1" tag -a -m tagged v1.0 main~3
}
