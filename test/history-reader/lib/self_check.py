"""Run the tests with stand-ins: a correct one, and one for each mistake.

The reader is stand-ins/reader.py, which runs git.  For the screen tests, a tig-rs from before the
option existed is built with stand-ins/tig-with-option.patch, so that stand-ins/main-view runs
instead of `git log` when the option is set.
"""

import argparse
import collections
import os
import random
import re
import shutil
import subprocess
import sys

from command_line import LAYERS, temporary_directory
from harness import ROOT, Suite
from runner import Clock, run_cases

STAND_INS = os.path.join(ROOT, "test/history-reader/stand-ins")
BEFORE_THE_OPTION = "1fef5dbacddc"
READER_LAYERS = ("contract", "small", "random", "special")
# A few failures are enough to know that a mistake is found, and by what.
ENOUGH = 12

CORRECT = ("none", "leaves-what-it-may")
READER_FAULTS = [
    "order-by-date", "other-parent-first", "only-first-parents", "a-commit-twice", "last-commit-missing", "roots-missing", "only-10000-commits", "newer-than-graph-missing", "parents-once",
    "mailmap-ignored", "mailmap-ignored-for-committer", "mailmap-file-ignored", "mailmap-of-current-directory", "mailmap-with-case",
    "timezone-without-zeros", "timezone-minus-zero", "date-too-large", "date-of-32-bits",
    "encoding-ignored", "invalid-utf-8-replaced", "text-after-nul", "end-of-text-dropped", "subject-of-one-line", "subject-cut-off", "unicode-spaces-stripped",
    "first-author-of-two", "headers-in-continuation", "newline-at-the-end", "arguments-ignored",
    "notes-ignored", "replacements-ignored", "grafts-ignored", "home-settings-ignored", "other-worktree", "owner-ignored",
    "status-0-when-git-fails", "status-0-after-half-of-the-history", "output-with-status-3", "commit-too-many-with-status-4", "half-a-record-with-status-4", "status-4-without-output",
    "always-left-to-git", "left-if-any-commit-is-missing", "left-without-reason-if-merges", "exit-status-1", "panics-when-git-fails", "crash-with-invalid-utf-8", "never-ends-when-git-fails",
    "process-left-behind", "daemon-left-behind", "noise-when-output-is-closed", "goes-on-when-output-is-closed", "writes-into-repository", "asks-git-for-everything",
]
TIG_FAULTS = [
    "git-log-as-before", "git-log-as-well", "commits-twice-after-failure", "incomplete-after-failure", "nothing-after-failure", "nothing-if-left-to-git", "message-when-left-to-git",
    "other-arguments-for-git", "old-history-after-refresh", "process-left-behind", "does-not-stop", "writes-into-repository", "writes-into-home", "order-by-date", "notes-ignored",
    "mailmap-ignored", "only-part-of-a-large-history", "ends-early", "option-always-on", "option-read-once",
]


def reader_with(directory, fault):
    path = os.path.join(directory, "reader-" + fault)
    if not os.path.exists(path):
        with open(path, "w") as file:
            file.write(f"#!/bin/sh\nexec /usr/bin/python3 -ISs '{STAND_INS}/reader.py' {fault} \"$@\"\n")
        os.chmod(path, 0o755)
    return path


def build_tig():
    """The directory with a tig-rs that has a stand-in for the option."""
    directory = os.path.join(ROOT, "target/history-reader-stand-in")
    programs, patch = os.path.join(directory, "target/release"), os.path.join(STAND_INS, "tig-with-option.patch")
    if not os.path.exists(os.path.join(programs, "tig-rs")) or os.path.getmtime(patch) > os.path.getmtime(os.path.join(programs, "tig-rs")):
        shutil.rmtree(directory, ignore_errors=True)
        os.makedirs(directory)
        print("building the stand-in for tig-rs", flush=True)
        script = 'git -C "$1" archive "$2" | tar -x && patch -sp1 < "$3" && cargo build --release --quiet'
        subprocess.run(["sh", "-ec", script, "sh", ROOT, BEFORE_THE_OPTION, patch], cwd=directory, check=True)
    return programs


def caught_by(failures):
    """The groups of tests that have failed, the most frequent first."""
    groups = collections.Counter(re.sub(r"/[^/]*$", "", name) if name.count("/") > 1 else name for name, _ in failures)
    return ", ".join(f"{group} ({count})" if count > 1 else group for group, count in groups.most_common(5))


def result(kind, fault, failures, clock, verbose):
    """Print a line; returns whether the outcome is the expected one."""
    expected = bool(failures) == (fault not in CORRECT)
    outcome = "accepted" if not failures else f"found by {caught_by(failures)}"
    print(f"[{'  OK' if expected else 'FAIL'}] {kind:6} {fault:36} {outcome}  ({clock.seconds():.0f} s)", flush=True)
    if not expected or verbose:
        for name, message in failures[:5]:
            print(f"    {name}\n      {message[:1500]}")
    return expected


def check_readers(options, directory):
    for fault in options.faults or [*CORRECT, *READER_FAULTS]:
        if fault not in [*CORRECT, *READER_FAULTS]:
            continue
        clock = Clock()
        suite = Suite(options.git, reader_with(directory, fault), os.path.join(directory, "reader " + fault))
        cases = [case for layer in READER_LAYERS for case in LAYERS[layer](suite)]
        random.Random(1).shuffle(cases)
        _, failures = run_cases(cases, options.jobs, enough=None if fault in CORRECT else ENOUGH)
        if len(failures) < ENOUGH:
            # Otherwise the run has been ended in the middle of a case.
            failures += [("contract/nothing-written", change) for change in suite.changed_copies()]
        yield result("reader", fault, failures, clock, options.verbose)
        shutil.rmtree(suite.directory, ignore_errors=True)


def check_tigs(options, directory):
    os.environ.update({"TIG_BIN_DIR": build_tig(), "STAND_IN_FOR_HISTORY_READER": os.path.join(STAND_INS, "main-view"), "TMPDIR": directory})
    for fault in options.faults or ["none", *TIG_FAULTS]:
        if fault not in ["none", *TIG_FAULTS]:
            continue
        clock = Clock()
        for name, value in (("STAND_IN_FAULT", fault), ("STAND_IN_ALWAYS", "1" if fault == "option-always-on" else None), ("STAND_IN_ONCE", "1" if fault == "option-read-once" else None)):
            os.environ.pop(name, None)
            if value:
                os.environ[name] = value
        suite = Suite(options.git, reader_with(directory, "leaves-what-it-may"), os.path.join(directory, "tig " + fault))
        _, failures = run_cases(list(LAYERS["screens"](suite)), options.jobs)
        yield result("tig", fault, failures, clock, options.verbose)
        shutil.rmtree(suite.directory, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(prog="test/history-reader/check-the-tests", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("faults", nargs="*", help="only these, instead of all")
    parser.add_argument("--part", choices=("reader", "tig"), help="only the reader on its own, or only tig-rs")
    parser.add_argument("--git", default=shutil.which("git"))
    parser.add_argument("--jobs", type=int, default=min(16, os.cpu_count() or 1))
    parser.add_argument("--verbose", action="store_true", help="show the first failures")
    options = parser.parse_args()
    directory = temporary_directory(False)
    results = []
    if options.part != "tig":
        results += check_readers(options, directory)
    if options.part != "reader":
        results += check_tigs(options, directory)
    print(f"{sum(results)} of {len(results)} as expected")
    return 0 if results and all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
