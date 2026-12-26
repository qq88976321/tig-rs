"""Section 3 of SPEC.md: with the option the first commit is not shown later, nor is everything.

Tig runs in a terminal without the option, with it, and without it once more, in random order, again
and again.  A one-sided Wilcoxon signed-rank test tells whether the differences within the rounds
are more than noise.  Only what is significant twice, the second time in new and twice as many
rounds, is a failure.  The two runs without the option have to pass the same test (the control).
"""

import argparse
import os
import random
import shutil
import signal
import sys
import tempfile
import time

from harness import ROOT, Suite, wait_until_gone
from make_repository import make_repository
from repositories import borrow
from terminal import Terminal, install_terminfo

SIGNIFICANT = 0.01
TIMEOUT = 100
CONFIGURATIONS = ("off", "on", "again")
METRICS = ("first commit", "everything")


def ranks_of(values):
    order = sorted(range(len(values)), key=lambda index: abs(values[index]))
    ranks, position = [0.0] * len(values), 0
    while position < len(order):
        end = position
        while end + 1 < len(order) and abs(values[order[end + 1]]) == abs(values[order[position]]):
            end += 1
        for index in order[position:end + 1]:
            ranks[index] = (position + end) / 2 + 1
        position = end + 1
    return ranks


def probability_of_noise(differences):
    """The one-sided p-value of the signed-rank test for differences that are too large."""
    differences = [difference for difference in differences if difference]
    ranks = [round(2 * rank) for rank in ranks_of(differences)]
    observed = sum(rank for rank, difference in zip(ranks, differences) if difference > 0)
    # The exact distribution: each rank counts or not, like tossing a coin.
    ways = [1] + [0] * sum(ranks)
    for rank in ranks:
        for total in range(len(ways) - 1, rank - 1, -1):
            ways[total] += ways[total - rank]
    return sum(ways[observed:]) / 2 ** len(ranks)


def estimate(differences):
    """The Hodges-Lehmann estimate: the median of the means of all pairs."""
    means = sorted((left + right) / 2 for index, left in enumerate(differences) for right in differences[index:])
    return (means[(len(means) - 1) // 2] + means[len(means) // 2]) / 2


class Measurement:
    def __init__(self, suite, tigs, repository, extra, with_option):
        self.suite, self.tigs, self.repository = suite, tigs, repository
        self.total = int(suite.git(["rev-list", "--count", "HEAD"], repository).stdout)
        subject = suite.git(["log", "-1", "--pretty=format:%s"], repository).stdout.decode("latin-1")
        self.first = subject[:20]
        self.homes = {}
        for name in CONFIGURATIONS:
            self.homes[name] = suite.scratch("home")
            os.mkdir(self.homes[name])
            with open(os.path.join(self.homes[name], ".tigrc"), "w") as file:
                file.write("set refresh-mode = manual\nset line-graphics = ascii\n" + extra)
                if with_option:
                    file.write(f"set history-reader = {'builtin' if name == 'on' else 'git'}\n")

    def once(self, name, wait=1):
        """The seconds until the first commit and until everything is shown; processes that are left
        `wait` seconds later are ended."""
        marker = f"HISTORY_READER_SPEED={os.getpid()}"
        environment = self.suite.environment({"HOME": self.homes[name], "TIGRC_SYSTEM": "", **self.suite.terminal, **dict([marker.split("=")])})
        environment.update({key: value for key, value in os.environ.items() if key.startswith("STAND_IN") or key in ("HISTORY_READER", "TMPDIR")})
        terminal = Terminal([self.tigs[name]], self.repository, environment)
        try:
            times = []
            for wanted in (self.first, f"commit 1 of {self.total} "):
                if not terminal.wait_for(wanted, TIMEOUT):
                    raise RuntimeError(f"{name}: '{wanted}' does not appear in {TIMEOUT} seconds:\n{terminal.text()}")
                times.append(time.monotonic() - terminal.started)
            terminal.send("q")
            terminal.wait_for_exit(10)
            return times
        finally:
            terminal.close()
            wait_until_gone(marker, wait)

    def rounds(self, count, source):
        """The times of `count` rounds: {metric: {configuration: [seconds]}}."""
        times = {metric: {name: [] for name in CONFIGURATIONS} for metric in METRICS}
        for _ in range(count):
            for name in source.sample(CONFIGURATIONS, len(CONFIGURATIONS)):
                for metric, seconds in zip(METRICS, self.once(name)):
                    times[metric][name].append(seconds)
        return times


def differences(times, name):
    return [new - old for new, old in zip(times[name], times["off"])]


def judge(case, measurement, rounds, source):
    """Prints the results; returns the metrics that are slower with the option, and in the control."""
    for name in CONFIGURATIONS:
        measurement.once(name)
    suspicious = {(metric, name) for metric in METRICS for name in ("on", "again")}
    for count in (rounds, 2 * rounds):
        times = measurement.rounds(count, source)
        for metric, name in sorted(suspicious):
            found = differences(times[metric], name)
            probability = probability_of_noise(found)
            before = sorted(times[metric]["off"])[count // 2]
            print(f"  {case:34} {metric:13} {'option ' if name == 'on' else 'control'} {before * 1000:9.1f} ms {estimate(found) * 1000:+9.2f} ms "
                  f"p={probability:.4f}{'  slower' if probability < SIGNIFICANT else ''}", flush=True)
            if probability >= SIGNIFICANT:
                suspicious.discard((metric, name))
        if not suspicious:
            break
        if count == rounds:
            print(f"  {case:34} again with twice as many rounds", flush=True)
    return [f"{case}: {metric}" for metric, name in sorted(suspicious) if name == "on"], [f"{case}: {metric}" for metric, name in sorted(suspicious) if name == "again"]


def repositories(suite, options):
    """(name, directory, further settings, rounds)"""
    def generated(kind, name):
        directory = suite.scratch(name)
        make_repository(suite, kind, directory)
        return directory

    def add_graph(directory):
        suite.git(["commit-graph", "write", "--reachable"], directory, timeout=600)
        return directory

    yield "50 commits", generated("linear=50", "50"), "", options.rounds
    yield "2000 commits", generated("linear=2000", "2000"), "", options.rounds
    yield "2000 commits, commit-graph", add_graph(generated("linear=2000", "2000-graph")), "", options.rounds
    for path in options.repository:
        name = os.path.basename(path.rstrip("/"))
        # The borrowed repository has no files, so that everything would be shown as changed.
        no_changes = "set show-changes = no\n"
        count = int(suite.git(["rev-list", "--count", "HEAD"], path, timeout=300).stdout)
        rounds = options.rounds if count < 200000 else min(options.rounds, max(8, options.rounds // 4))
        yield name, borrow(suite, path, name), no_changes, rounds
        yield name + ", commit-graph", add_graph(borrow(suite, path, name + "-graph")), no_changes, rounds
        yield name + ", commit-graph-cache", borrow(suite, path, name + "-cache"), no_changes + "set commit-graph-cache = yes\n", rounds


def delayed(suite, tig, seconds):
    """A tig that starts a little later."""
    path = suite.scratch("delayed")
    with open(path, "w") as file:
        file.write(f"#!/bin/sh\nsleep {seconds}\nexec '{tig}' \"$@\"\n")
    os.chmod(path, 0o755)
    return path


def write_cache(measurement):
    """The first start does it, in the background."""
    for name in CONFIGURATIONS:
        measurement.once(name, wait=120)
        if not any("commit-graph-chain" in files for _, _, files in os.walk(os.path.join(measurement.homes[name], ".cache"))):
            raise RuntimeError(f"{name}: tig has not written the commit-graph cache")


def main():
    parser = argparse.ArgumentParser(prog="test/history-reader/speed", description=__doc__)
    parser.add_argument("--repository", action="append", default=[], help="a large repository, which is not changed; can be repeated")
    parser.add_argument("--rounds", type=int, default=40, help="a quarter of it for more than 200,000 commits")
    parser.add_argument("--seed", type=int, default=0, help="for the order of the runs")
    parser.add_argument("--tig", default=os.path.join(os.environ.get("TIG_BIN_DIR") or os.path.join(ROOT, "target/release"), "tig-rs"))
    parser.add_argument("--only", help="only repositories with this in their name")
    parser.add_argument("--check-itself", metavar="MILLISECONDS", type=float, help="compare tig with a tig that starts later, which has to be noticed")
    options = parser.parse_args()
    checks_itself = options.check_itself is not None
    reader = os.environ.get("HISTORY_READER", os.path.join(ROOT, "target/release/history-reader"))
    if not checks_itself and not os.path.exists(reader):
        print(f"[skipped] {reader} does not exist yet: nothing has been measured")
        return 0
    if options.rounds < 8:
        parser.error("fewer than 8 rounds cannot show anything")
    # So that a signal does not leave the directory behind.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    directory = os.path.realpath(tempfile.mkdtemp(prefix="history-reader-speed-"))
    try:
        suite = Suite(shutil.which("git"), None, directory)
        suite.terminal = install_terminfo(directory)
        tigs = {name: options.tig for name in CONFIGURATIONS}
        if checks_itself:
            now, later = delayed(suite, options.tig, 0), delayed(suite, options.tig, options.check_itself / 1000)
            tigs = {"off": now, "on": later, "again": now}
        source, slower, unsound = random.Random(options.seed), [], []
        for name, repository, extra, rounds in repositories(suite, options):
            if options.only and options.only not in name:
                continue
            measurement = Measurement(suite, tigs, repository, extra, not checks_itself)
            if "commit-graph-cache" in extra:
                write_cache(measurement)
            found = judge(name, measurement, rounds, source)
            slower += found[0]
            unsound += found[1]
    finally:
        shutil.rmtree(directory, ignore_errors=True)
    for case in unsound:
        print(f"[FAIL] the control is slower than itself, the machine is not quiet enough: {case}")
    for case in slower:
        print(f"[{'  OK' if checks_itself else 'FAIL'}] slower with the option: {case}")
    if checks_itself and not slower:
        print("[FAIL] the delay has not been noticed")
    if checks_itself:
        return 0 if slower and not unsound else 1
    return 2 if unsound else 1 if slower else 0


if __name__ == "__main__":
    sys.exit(main())
