"""The options of `run`, and which layers it runs."""

import argparse
import atexit
import os
import shlex
import shutil
import signal
import sys
import tempfile

import contract
import histories
import repositories
import special
import whole_suite
from harness import ROOT, Suite
from runner import Clock, report, run_cases

LAYERS = {"contract": contract.cases, "small": histories.small_histories, "random": histories.random_histories, "special": special.cases,
          "repositories": repositories.cases, "screens": whole_suite.screen_tests, "suite": whole_suite.cases}
ONLY_IN_FULL_MODE = {"suite"}
DEFAULT_READER = os.path.join(ROOT, "target/release/history-reader")


def parse(arguments):
    parser = argparse.ArgumentParser(prog="test/history-reader/run", description=__doc__)
    parser.add_argument("--full", action="store_true", help="all cases (about a quarter of an hour); the default takes about a minute")
    parser.add_argument("--layer", action="append", choices=LAYERS, help="only this layer; can be repeated")
    parser.add_argument("--only", action="append", metavar="PATTERN", help="only cases with matching names, e.g. 'random/seed-7'")
    parser.add_argument("--seed", type=int, default=0, help="the first seed of the random histories")
    parser.add_argument("--git", action="append", help="the git to compare with; can be repeated (default: the one in PATH)")
    parser.add_argument("--repository", action="append", default=[], help="a repository to compare in, which is not changed; can be repeated")
    parser.add_argument("--reader", default=os.environ.get("HISTORY_READER", DEFAULT_READER), help="the program under test")
    parser.add_argument("--jobs", type=int, default=min(16, os.cpu_count() or 1))
    parser.add_argument("--keep", action="store_true", help="keep the repositories")
    parser.add_argument("--verbose", action="store_true")
    return parser.parse_args(arguments)


def rerun_command(options, git):
    words = ["test/history-reader/run"]
    if options.full:
        words.append("--full")
    if options.seed:
        words.append(f"--seed={options.seed}")
    words += [f"--repository={repository}" for repository in options.repository]
    if options.git:
        words.append(f"--git={git}")
    if options.reader != DEFAULT_READER:
        words.append(f"--reader={options.reader}")
    return shlex.join(words)


def temporary_directory(keep):
    # Not removed by a context manager, so that a signal does not leave it behind either.
    directory = os.path.realpath(tempfile.mkdtemp(prefix="history-reader-"))
    if keep:
        print(f"the repositories are kept in {directory}")
    else:
        atexit.register(shutil.rmtree, directory, ignore_errors=True)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    return directory


def default_layers(full):
    return [layer for layer in LAYERS if full or layer not in ONLY_IN_FULL_MODE]


def main(arguments=None):
    options = parse(arguments)
    if not os.path.exists(options.reader):
        print(f"[skipped] {options.reader} does not exist yet: nothing has been tested")
        return 0
    failed = False
    for git in options.git or [shutil.which("git")]:
        clock = Clock()
        suite = Suite(os.path.abspath(git), os.path.abspath(options.reader), temporary_directory(options.keep), options.full)
        suite.seed, suite.keep, suite.repositories = options.seed, options.keep, options.repository
        print(f"git {suite.version}, {'full' if options.full else 'quick'} mode", flush=True)
        cases = [case for layer in options.layer or default_layers(options.full) for case in LAYERS[layer](suite)]
        counts, failures = run_cases(cases, options.jobs, options.only, options.verbose)
        for change in suite.changed_copies():
            counts["contract"]["failed"] += 1
            failures.append(("contract/nothing-written", f"the reader has changed a repository: {change}"))
        report(counts, failures, clock.seconds(), rerun_command(options, git))
        failed = failed or bool(failures)
    return 1 if failed else 0
