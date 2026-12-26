"""Run cases in parallel and say how to run the failed ones again."""

import collections
import fnmatch
import itertools
import multiprocessing
import signal
import time
import traceback

from harness import Failure

Case = collections.namedtuple("Case", "name run")


class Skipped(Exception):
    pass


class Clock:
    def __init__(self):
        self.start = time.monotonic()

    def seconds(self):
        return time.monotonic() - self.start


def attempt(case):
    clock = Clock()
    outcome, message = outcome_of(case)
    return outcome, message, clock.seconds()


def outcome_of(case):
    try:
        case.run()
    except Failure as failure:
        return "failed", str(failure)
    except Skipped as reason:
        return "skipped", str(reason)
    except Exception:
        return "failed", "the test itself failed:\n" + traceback.format_exc()
    return "passed", ""


def work(cases, positions, results, stopping):
    signal.signal(signal.SIGTERM, signal.SIG_DFL)
    while (position := positions.get()) is not None and not stopping.is_set():
        results.put((position, *attempt(cases[position])))
    results.put(None)


def run_cases(cases, jobs, only=None, verbose=False, enough=None):
    """The numbers of passed, failed and skipped cases by layer, and the failures, of which `enough` end the run."""
    cases = [case for case in cases if not only or any(fnmatch.fnmatchcase(case.name, pattern) for pattern in only)]
    names = collections.Counter(case.name for case in cases)
    if len(names) != len(cases):
        raise ValueError(f"the names of cases are not unique: {names.most_common(3)}")
    counts, failures = collections.defaultdict(collections.Counter), []
    # Processes, as threads would spend their time waiting for each other.  They are forked, because
    # the cases are closures.
    context = multiprocessing.get_context("fork")
    positions, results, stopping = context.SimpleQueue(), context.SimpleQueue(), context.Event()
    workers = [context.Process(target=work, args=(cases, positions, results, stopping), daemon=True) for _ in range(min(jobs, len(cases)))]
    for worker in workers:
        worker.start()
    queue = iter([*range(len(cases)), *[None] * len(workers)])
    # Not all at once: a pipe holds only so many.
    for position in itertools.islice(queue, 4 * len(workers)):
        positions.put(position)
    working = len(workers)
    while working:
        result = results.get()
        if result is None:
            working -= 1
            continue
        for following in itertools.islice(queue, 1):
            positions.put(following)
        position, outcome, message, seconds = result
        name = cases[position].name
        counts[name.split("/")[0]][outcome] += 1
        if outcome == "failed":
            failures.append((name, message))
        if outcome == "skipped" or verbose:
            print(f"  {outcome:8} {name}{': ' + message if message else ''} ({seconds:.2f} s)", flush=True)
        if enough and len(failures) >= enough:
            stopping.set()
    for worker in workers:
        worker.join()
    return counts, sorted(failures)


def report(counts, failures, seconds, again, limit=40):
    for name, message in failures[:limit]:
        print(f"[FAIL] {name}\n    {message}\n    again: {again} --only '{name}'")
    if len(failures) > limit:
        print(f"... and {len(failures) - limit} more")
    for layer, count in sorted(counts.items()):
        print(f"{layer:14} {count['passed']:6} passed {count['failed']:5} failed {count['skipped']:4} skipped")
    print(f"{'total':14} {sum(c['passed'] for c in counts.values()):6} passed {len(failures):5} failed "
          f"{sum(c['skipped'] for c in counts.values()):4} skipped   {seconds:.0f} s", flush=True)
