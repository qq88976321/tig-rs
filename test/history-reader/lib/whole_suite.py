"""Run all other screen tests of tig-rs without and with the option: the same ones have to pass."""

import contextlib
import multiprocessing.pool
import os
import pty
import re
import shutil

from harness import ROOT, Failure
from runner import Case, Skipped

# They compare all settings, of which the option is one, with a list.
COMPARE_ALL_SETTINGS = {"tigrc/save-option-test", "tigrc/builtin-save-test", "tigrc/append-option-test"}

# It looks at what `git log` is called with, which is not needed any more.
WITHOUT_GIT_LOG = re.compile(r"(?m)^\[FAIL\] git-log-calls not found\n")

WRAPPER = """#!/bin/sh
# A test that has a file of its own for $TIGRC_EXTRA keeps it.
[ -n "${{TIGRC_EXTRA+set}}" ] || export TIGRC_EXTRA='{settings}'
exec '{tig}' "$@"
"""


def tig_directory():
    return os.environ.get("TIG_BIN_DIR") or os.path.join(ROOT, "target/release")


def failed_tests(suite, option, only):
    """The tests that fail with their messages, and all that have a result."""
    directory = suite.scratch("tig-rs")
    shutil.copytree(os.path.join(ROOT, "test"), os.path.join(directory, "test"), symlinks=True, ignore=lambda parent, _: ["tmp", "history-reader"] if parent == os.path.join(ROOT, "test") else [])
    shutil.copy2(os.path.join(ROOT, "run-tests.sh"), directory)
    programs = os.path.join(directory, "bin")
    os.mkdir(programs)
    settings = os.path.join(directory, "settings")
    with open(settings, "w") as file:
        file.write("set history-reader = builtin\n" if option else "")
    wrapper = os.path.join(programs, "tig")
    with open(wrapper, "w") as file:
        file.write(WRAPPER.format(settings=settings, tig=os.path.join(tig_directory(), "tig-rs")))
    os.chmod(wrapper, 0o755)
    os.symlink(os.path.join(tig_directory(), "test-graph"), os.path.join(programs, "test-graph"))
    # The settings of the user's git are of no interest, but the tests expect the usual locale and PATH.
    environment = {**os.environ, "TIG_BIN_DIR": programs, "HOME": suite.home, "HISTORY_READER_REAL_GIT": suite.git_path, "PATH": suite.bin + ":" + os.environ["PATH"]}
    tests = [os.path.join("test", test) for test in only]
    run_in_terminal(["./run-tests.sh", *tests], directory, environment)
    results, finished = {}, set()
    for parent, _, files in os.walk(os.path.join(directory, "test/tmp")):
        if ".test-result" in files:
            name = os.path.relpath(parent, os.path.join(directory, "test/tmp"))
            finished.add(name)
            with open(os.path.join(parent, ".test-result"), errors="replace") as file:
                result = WITHOUT_GIT_LOG.sub("", file.read())
            if re.search(r"(?m)^ *\[FAIL\]", result):
                results[name] = result
    return results, finished


def run_in_terminal(command, cwd, environment):
    pid, descriptor = pty.fork()
    if pid == 0:
        os.chdir(cwd)
        os.execvpe(command[0], command, environment)
    with contextlib.suppress(OSError):
        while os.read(descriptor, 1 << 16):
            pass
    os.close(descriptor)
    os.waitpid(pid, 0)


def compare(suite, only=()):
    # Two threads that only wait.
    with multiprocessing.pool.ThreadPool(2) as pool:
        (without, finished), (with_option, finished_with_option) = pool.starmap(failed_tests, [(suite, False, only), (suite, True, only)])
    if not finished:
        raise Failure("no test has a result")
    worse = {name: result for name, result in with_option.items() if name not in without and name not in COMPARE_ALL_SETTINGS}
    worse.update({name: "ended early, only with the option" for name in finished - finished_with_option})
    if worse:
        raise Failure(f"{len(worse)} of {len(finished)} tests fail only with the option:\n" + "\n".join(f"{name}:\n{result[:1500]}" for name, result in sorted(worse.items())))


def create_shared_repository(suite):
    """libtest.sh creates this repository if it is missing, which fails if several tests do so at once."""
    directory = os.path.join(ROOT, "test/tmp")
    if not os.path.isdir(os.path.join(directory, ".git")):
        os.makedirs(directory, exist_ok=True)
        suite.git(["init", "-q"], directory)


def screen_tests(suite):
    """The screen tests in this directory, with the reader and the git under test."""
    def run(name):
        environment = {**os.environ, "HISTORY_READER": suite.reader, "PATH": suite.bin + ":" + os.environ["PATH"]}
        run_in_terminal(["./run-tests.sh", "test/history-reader/" + name], ROOT, environment)
        directory = os.path.join(ROOT, "test/tmp/history-reader", name)
        found = {}
        for kind in (".test-skipped", ".test-result"):
            if os.path.exists(os.path.join(directory, kind)):
                with open(os.path.join(directory, kind), errors="replace") as file:
                    found[kind] = file.read()
        if ".test-skipped" in found:
            raise Skipped(found[".test-skipped"].strip())
        result = found.get(".test-result", "")
        if "[OK]" not in result or "[FAIL]" in result:
            failures = [line for line in result.splitlines() if "[OK]" not in line]
            raise Failure("\n".join(failures[:80]) or f"no results, see {directory}")
    create_shared_repository(suite)
    for name in sorted(os.listdir(os.path.join(ROOT, "test/history-reader"))):
        if name.endswith("-test"):
            yield Case("screens/" + name, lambda name=name: run(name))


def cases(suite):
    yield Case("suite/all-other-screen-tests", lambda: compare(suite))
