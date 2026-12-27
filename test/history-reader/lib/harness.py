"""Run the reader and git on the same history, and compare what they do."""

import contextlib
import fcntl
import glob
import os
import re
import select
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
FORMAT = "commit %m %H %P%x00%aN <%aE> %ad%x00%cN <%cE> %cd%x00%s%x00%N%x03"
OPTIONS = ["--encoding=UTF-8", "--topo-order", "--date=raw", "--parents", "--no-color", "--show-notes"]
MAIN_VIEW = OPTIONS + ["--pretty=format:" + FORMAT, "--"]
MAIN_VIEW_HEAD = OPTIONS + ["--pretty=format:" + FORMAT, "HEAD", "--"]

DONE, LEFT_TO_GIT, FAILED = 0, 3, 4
RECORD_END = re.compile(rb"\x03\n(?=commit . [0-9a-f]{40})")
TIMEOUT = 60


class Failure(Exception):
    pass


class Result:
    def __init__(self, status, stdout, stderr):
        self.status, self.stdout, self.stderr = status, stdout, stderr


def record_boundaries(output):
    """The lengths of all prefixes of `output` that consist of whole records."""
    ends = {0}
    for match in RECORD_END.finditer(output):
        ends.update((match.start() + 1, match.end()))
    if output.endswith(b"\x03"):
        ends.add(len(output))
    if output.endswith(b"\x03\n"):
        ends.update((len(output) - 1, len(output)))
    return ends


def first_difference(expected, actual):
    old, new = RECORD_END.split(expected), RECORD_END.split(actual)
    for number, (left, right) in enumerate(zip(old, new)):
        if left != right:
            offset = next((i for i, (a, b) in enumerate(zip(left, right)) if a != b), min(len(left), len(right)))
            start = max(0, offset - 60)
            return (f"record {number + 1} of {len(old)}, byte {offset}:\n"
                    f"      git:    {left[start:offset + 100]!r}\n      reader: {right[start:offset + 100]!r}")
    return f"git prints {len(old)} records ({len(expected)} bytes), the reader {len(new)} ({len(actual)} bytes)"


def without_undefined(output, commit_id):
    """`output`, whose first record is `commit_id`, without what git cannot know about that commit."""
    header, separator, rest = output.partition(b"\0")
    if not separator or commit_id.encode() not in header:
        return output
    ends = [match.end() for match in RECORD_END.finditer(rest)]
    return header + b"\0...\x03" + (b"\n" + rest[ends[-1]:] if ends else b"")


def judge(git, reader, must_serve):
    """Why `reader` breaks the contract, given what `git` did; `None` if it does not."""
    reason = reader.stderr.decode("utf-8", "replace").strip()
    if reader.status is None:
        return "the reader did not finish in time"
    if b"panicked at" in reader.stderr:
        return f"the reader panicked: {reason}"
    if reader.status not in (DONE, LEFT_TO_GIT, FAILED):
        return f"exit status {reader.status}: {reason}"
    if reader.status != DONE and (not reason or "\n" in reason):
        return f"status {reader.status} has to come with one line on standard error, not {reason!r}"
    if reader.status == LEFT_TO_GIT and reader.stdout:
        return f"status 3 after {len(reader.stdout)} bytes of output"
    if reader.status == FAILED:
        if not reader.stdout:
            return "status 4 without output"
        if not git.stdout.startswith(reader.stdout):
            return "status 4, and not a prefix: " + first_difference(git.stdout, reader.stdout)
        if len(reader.stdout) not in record_boundaries(git.stdout):
            return f"status 4 in the middle of a record: ...{reader.stdout[-60:]!r}"
    if reader.status == DONE:
        if git.status != 0:
            return f"status 0 although git fails with {git.status}: {git.stderr[-200:]!r}"
        if git.stdout != reader.stdout:
            return "status 0, but " + first_difference(git.stdout, reader.stdout)
    if must_serve and git.status == 0 and reader.status != DONE:
        return f"left to git (status {reader.status}), which is not allowed here: {reason}"
    return None


def snapshot(directory):
    """What must not change: the name, size, time and mode of everything below `directory`."""
    found = {}
    for parent, directories, files in os.walk(directory):
        for name in directories + files:
            path = os.path.join(parent, name)
            info = os.lstat(path)
            found[os.path.relpath(path, directory)] = (info.st_size, info.st_mtime_ns, info.st_mode)
    return found


def processes_with(marker):
    """The processes that have `marker` in their environment."""
    found = []
    if sys.platform == "darwin":
        listing = subprocess.run(["ps", "-axwwE", "-o", "pid=,stat=,command="], stdout=subprocess.PIPE, check=True).stdout
        for pid, state, command in (line.split(None, 2) for line in listing.splitlines() if len(line.split(None, 2)) == 3):
            if marker.encode() in command and not state.startswith(b"Z"):
                found.append(int(pid))
        return found
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            with open(f"/proc/{pid}/environ", "rb") as environ, open(f"/proc/{pid}/stat", "rb") as state:
                if marker.encode() in environ.read() and b") Z " not in state.read():
                    found.append(int(pid))
        except OSError:
            continue
    return found


def wait_until_gone(marker, seconds):
    """The processes that are still there after `seconds`; they are ended."""
    deadline = time.monotonic() + seconds
    while (left := processes_with(marker)) and time.monotonic() < deadline:
        time.sleep(0.05)
    for pid in left:
        with contextlib.suppress(ProcessLookupError):
            os.kill(pid, signal.SIGKILL)
    return left


class Suite:
    """The programs under test, the environment and the temporary files of a run."""

    def __init__(self, git, reader, directory, full=False):
        self.git_path, self.reader, self.directory, self.full = git, reader, directory, full
        self.home = os.path.join(directory, "home")
        self.bin = os.path.join(directory, "bin")
        os.makedirs(self.home)
        os.makedirs(self.bin)
        os.symlink(git, os.path.join(self.bin, "git"))
        self.version = self.git(["version"], directory).stdout.decode().split()[2]
        self.seed, self.keep, self.repositories = 0, False, []

    def git_at_least(self, *version):
        return tuple(int(part) for part in re.findall(r"\d+", self.version)[:2]) >= version

    def environment(self, extra=None):
        environment = {
            "HOME": self.home, "PATH": f"{self.bin}:/usr/bin:/bin", "GIT_CONFIG_NOSYSTEM": "1", "TZ": "UTC",
            "LANG": "C.UTF-8", "LC_ALL": "C.UTF-8", "GIT_TEST_FSYNC": "0", "TERM": "dumb", "HISTORY_READER_REAL_GIT": self.git_path,
            "GIT_AUTHOR_NAME": "A", "GIT_AUTHOR_EMAIL": "a@example.net", "GIT_AUTHOR_DATE": "1000000000 +0000",
            "GIT_COMMITTER_NAME": "C", "GIT_COMMITTER_EMAIL": "c@example.net", "GIT_COMMITTER_DATE": "1000000000 +0000",
        }
        for name, value in (extra or {}).items():
            environment[name] = value
            if value is None:
                del environment[name]
        return environment

    def execute(self, command, cwd, env=None, stdin=b"", timeout=TIMEOUT):
        alive_read, alive_write = os.pipe()
        process = subprocess.Popen(command, cwd=cwd, env=self.environment(env), stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, pass_fds=[alive_write],
                                   start_new_session=True)
        os.close(alive_write)
        try:
            stdout, stderr = process.communicate(stdin, timeout)
            result = Result(process.returncode, stdout, stderr)
            # Everything the program has started holds the pipe, unless it has closed it.
            result.left_behind = not select.select([alive_read], [], [], 2)[0]
        except subprocess.TimeoutExpired:
            result = Result(None, b"", b"")
            result.left_behind = False
            with contextlib.suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGKILL)
            process.communicate()
        finally:
            os.close(alive_read)
        if result.left_behind:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(process.pid, signal.SIGKILL)
        return result

    def git(self, args, cwd, env=None, stdin=b"", check=True, timeout=TIMEOUT):
        result = self.execute([self.git_path, *args], cwd, env, stdin, timeout)
        if check and result.status != 0:
            raise RuntimeError(f"git {' '.join(args)}: status {result.status}: {result.stderr[-500:]!r}")
        return result

    def compare(self, cwd, args=MAIN_VIEW, env=None, must_serve=True, unchanged=None, undefined=None, reader_first=False):
        """Compare the reader with git; `unchanged` is a directory that must stay as it is, and
        `undefined` the newest commit, if git prints whatever is in its memory for it."""
        early = self.execute([self.reader, *args], cwd, env) if reader_first else None
        expected = self.git(["log", *args], cwd, env, check=False)
        before = unchanged and snapshot(unchanged)
        reader = early or self.execute([self.reader, *args], cwd, env)
        if undefined:
            for result in (expected, reader):
                result.stdout = without_undefined(result.stdout, undefined)
        problem = judge(expected, reader, must_serve)
        if not problem and reader.left_behind:
            problem = "a process is left behind"
        if not problem and unchanged:
            after = snapshot(unchanged)
            changed = sorted(set(before.items()) ^ set(after.items()))
            if changed:
                problem = f"the reader changed {changed[0][0]}"
        if problem:
            raise Failure(problem)
        return expected, reader

    def scratch(self, name="repo"):
        return os.path.join(tempfile.mkdtemp(dir=self.directory), name)

    def copy_of(self, key, build):
        """This process's copy of the repository that `build(directory)` makes."""
        farm = os.path.join(self.directory, "farms", key.replace("/", " "))
        template, copy = os.path.join(farm, "template"), os.path.join(farm, f"copy-{os.getpid()}", "repo")
        if os.path.exists(copy):
            return copy
        os.makedirs(farm, exist_ok=True)
        with open(os.path.join(farm, "lock"), "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            if not os.path.exists(template):
                build(os.path.join(farm, "unfinished"))
                os.rename(os.path.join(farm, "unfinished"), template)
        shutil.copytree(template, copy, symlinks=True, ignore=lambda parent, _: ["objects"] if parent.endswith(".git") else [])
        # Git replaces the files of objects instead of changing them, so that links are enough.
        subprocess.run(["cp", "-al", os.path.join(template, ".git/objects"), os.path.join(copy, ".git/objects")], check=True)
        return copy

    def fresh_copy_of(self, key, build):
        """Another copy, to do anything with."""
        copy = self.scratch()
        subprocess.run(["cp", "-a", self.copy_of(key, build), copy], check=True)
        return copy

    def changed_copies(self):
        """What the reader has changed in the copies, apart from the files that the tests replace."""
        replaced = re.compile(r"(HEAD|\.mailmap|\.git/objects/info(/commit-graph)?)$")
        changed = []
        for template in glob.glob(os.path.join(self.directory, "farms/*/template")):
            farm = os.path.dirname(template)
            expected = {name: size for name, (size, _, mode) in snapshot(template).items() if not stat.S_ISDIR(mode)}
            for copy in glob.glob(os.path.join(farm, "copy-*/repo")):
                found = {name: size for name, (size, _, mode) in snapshot(copy).items() if not stat.S_ISDIR(mode)}
                names = {name for name, _ in set(expected.items()) ^ set(found.items())}
                changed += [f"{os.path.basename(farm)}: {name}" for name in sorted(names) if not replaced.search(name)]
        return changed
