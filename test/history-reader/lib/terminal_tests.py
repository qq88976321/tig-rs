"""Use tig in a terminal while it loads a large history: `terminal_tests.py TIG`.

Prints a line for each check, like the results of the other screen tests.  The same is done without
the option, so that a failure is one of the option and not of tig or of the test.
"""

import contextlib
import difflib
import multiprocessing
import os
import shutil
import sys
import tempfile
import time

sys.dont_write_bytecode = True

from harness import Suite, wait_until_gone  # noqa: E402
from make_repository import make_repository  # noqa: E402
from terminal import Terminal, install_terminfo  # noqa: E402

COMMITS = 120000
LAST = ":move-last-line\r"
NEWEST = f"commit {COMMITS - 1}"
ENOUGH = 6
READERS = ("off", "on")


class Session:
    """A running tig; its processes are found by a variable."""
    count = 0

    def __init__(self, tests, repository, reader, arguments=(), extra=""):
        Session.count += 1
        self.marker = f"HISTORY_READER_SESSION={os.getpid()}-{Session.count}"
        home = os.path.join(tests.directory, f"home-{os.getpid()}-{Session.count}")
        os.mkdir(home)
        with open(os.path.join(home, ".tigrc"), "w") as file:
            file.write(f"set line-graphics = ascii\nset refresh-mode = manual\n{extra}\n")
            if reader == "on":
                file.write("set history-reader = builtin\n")
        environment = tests.suite.environment({"HOME": home, "TIGRC_SYSTEM": "", **tests.terminal, **dict([self.marker.split("=")])})
        environment.update({name: value for name, value in os.environ.items() if name.startswith("STAND_IN") or name in ("HISTORY_READER", "TMPDIR")})
        self.terminal = Terminal([tests.tig, *arguments], os.path.join(tests.directory, repository), environment)

    def left_behind(self):
        return wait_until_gone(self.marker, 3)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.terminal.close()
        wait_until_gone(self.marker, 0)


class Tests:
    def __init__(self, tig, directory):
        self.tig, self.directory = tig, directory
        self.suite = Suite(os.environ["HISTORY_READER_REAL_GIT"], None, directory)
        self.terminal = install_terminfo(directory)
        make_repository(self.suite, f"linear={COMMITS}", self.path("large"))
        self.suite.git(["commit-graph", "write", "--reachable"], self.copy("large", "large-graph"))
        make_repository(self.suite, "linear=300", self.path("notes"))
        self.suite.git(["notes", "add", "-m", "note", "HEAD~2"], self.path("notes"))

    def path(self, name):
        return os.path.join(self.directory, name)

    def copy(self, source, target):
        shutil.copytree(self.path(source), self.path(target))
        return self.path(target)

    def quit(self, repository, delay, how):
        """Problems when tig is quit `delay` seconds after it has started or, if negative, shown commits."""
        for reader in READERS:
            with Session(self, repository, reader) as session:
                terminal = session.terminal
                if delay < 0:
                    terminal.wait_for(NEWEST)
                terminal.read_for(abs(delay))
                if how == "hang-up":
                    terminal.hang_up()
                else:
                    # Keys that arrive before tig has set up the terminal are lost.
                    terminal.wait_for("[main]", 5)
                    terminal.send(how)
                seconds = terminal.wait_for_exit(5)
                if seconds is None:
                    yield f"{reader}: still running after 5 seconds"
                elif how != "hang-up" and terminal.status != 0:
                    yield f"{reader}: exit status {terminal.status}"
                if left := session.left_behind():
                    yield f"{reader}: processes left behind: {left}"

    def reaches(self, terminal, position, title):
        """Ask for `position` until everything is loaded and `title` says that it is reached."""
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            terminal.send(position)
            terminal.settle()
            if title in terminal.text():
                return True
            if terminal.has_ended:
                break
        return False

    def same_end(self, repository, keys, total=COMMITS, arguments=(), extra=""):
        """Problems when `keys` are used while tig loads: pairs of seconds or a text to wait for, and
        what to type then."""
        screens = {}
        for reader in READERS:
            with Session(self, repository, reader, arguments, extra) as session:
                terminal = session.terminal
                if not terminal.wait_for("[main]", 30):
                    yield f"{reader}: no main view"
                for moment, text in keys:
                    if isinstance(moment, str):
                        terminal.wait_for(moment)
                    else:
                        terminal.read_for(moment)
                    terminal.send(text)
                screens[reader] = ""
                if not keys:
                    if not terminal.wait_for(f" of {total} "):
                        yield f"{reader}: does not load {total} commits"
                    terminal.settle()
                    screens[reader] = terminal.text() + "\n"
                # How far tig has come when it gets the keys is a matter of chance, so that only the
                # end can be compared.
                for position, title in ((":1\r", f"commit 1 of {total} "), (LAST, f"commit {total} of {total} ")):
                    if not self.reaches(terminal, position, title):
                        yield f"{reader}: does not get to {title}"
                        break
                    # Without the status line, where a message about the first tries can be left.
                    screens[reader] += terminal.text().rpartition("\n")[0] + "\n"
                terminal.send(":quit\r")
                if terminal.wait_for_exit(5) is None:
                    yield f"{reader}: does not quit"
                if left := session.left_behind():
                    yield f"{reader}: processes left behind: {left}"
        if not screens["off"].strip():
            yield "the screen is empty"
        if screens["off"] != screens["on"]:
            yield "\n".join(["the screens differ:", *difflib.unified_diff(screens["off"].split("\n"), screens["on"].split("\n"), "off", "on", "", "", 0, "")])

    def checks(self):
        for repository in ("large", "large-graph"):
            for delay in (0, 0.03, 0.15, 0.3, -0.001, -0.05):
                for how, keys in (("q", "q"), ("hang-up", "hang-up")):
                    yield f"{how} after {delay} s in {repository}", self.quit, (repository, delay, keys)
            endings = {
                "loading": [], "last line": [(0, LAST)], "last line later": [(0.2, LAST)], "search": [(0, f"/commit {COMMITS - 500}$\r")],
                "search far": [(0, "/commit 77$\r")], "go to line": [(0.1, ":1000\r")], "open a commit": [(NEWEST, "\r"), ("[diff]", "q"), (0, LAST)],
                "refresh": [(0, "R"), (0.05, "R"), (0.2, "R"), (0, LAST)], "references and back": [(0.1, "r"), ("[refs]", "q"), (0, LAST)],
                "option off while loading": [(0.1, ":set history-reader = git\r"), (0, "R"), (0.2, LAST)],
                "option on while loading": [(0.1, ":set history-reader = builtin\r"), (0, "R"), (0.2, LAST)],
                "stop and load again": [(NEWEST, "z"), (0.1, "R"), (0.3, LAST)], "other view while loading": [(NEWEST, "l"), ("[log]", "q"), (0, LAST)],
            }
            for name, keys in endings.items():
                yield f"{name} in {repository}", self.same_end, (repository, keys)
        # The status line shows messages, which :save-display does not contain.
        for name, total, arguments in (("notes", 300, ["HEAD"]), ("all branches", 301, ["--all"]), ("a limit", 5, ["-n", "5"])):
            yield f"no message with {name}", self.same_end, ("notes", [], total, arguments)
        yield "no message with the commit-graph cache", self.same_end, ("large", [], COMMITS, (), "set commit-graph-cache = yes")

    def run(self):
        checks = list(self.checks())
        with multiprocessing.get_context("fork").Pool(min(8, os.cpu_count() or 1)) as pool:
            jobs = [(name, pool.apply_async(problems_of, (function, arguments))) for name, function, arguments in checks]
            failures = 0
            for name, job in jobs:
                problem = job.get()
                print(f"[FAIL] {name}: {problem}" if problem else f"  [OK] {name}", flush=True)
                failures += bool(problem)
                if failures == ENOUGH:
                    # Each of them may have waited for half a minute.
                    print(f"[NOTE] ended after {ENOUGH} failures", flush=True)
                    break


def problems_of(function, arguments):
    return "\n".join(function(*arguments))


def main():
    directory = os.path.realpath(tempfile.mkdtemp(prefix="terminal-tests-"))
    with contextlib.ExitStack() as stack:
        stack.callback(shutil.rmtree, directory, ignore_errors=True)
        Tests(sys.argv[1], directory).run()


main()
