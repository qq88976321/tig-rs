"""Layer 6: compare the reader with git in repositories that exist, without writing into them.

Each is also read through a repository beside it that borrows its objects, so that HEAD, the
references and the commit-graph can be varied.
"""

import os
import random
import shutil

from contract import asked_commits
from harness import MAIN_VIEW, MAIN_VIEW_HEAD, TIMEOUT, Failure, judge
from objects import set_head
from runner import Case

SMALL = 200000


def stream_compare(suite, directory, args, env=None, must_serve=False):
    """Like Suite.compare, but without keeping the output, which can be some hundred megabytes."""
    paths = [os.path.join(suite.scratch("output")) for _ in range(2)]
    results = []
    for path, command in zip(paths, ([suite.git_path, "log", *args], [suite.reader, *args])):
        script = 'output=$1; shift; exec "$@" > "$output"'
        results.append(suite.execute(["sh", "-c", script, "sh", path, *command], directory, env, timeout=TIMEOUT * 5))
    git, reader = results
    if git.status is None:
        raise RuntimeError("git has not finished in time")
    if reader.status == 0 and git.status == 0:
        if not same_content(*paths):
            for result, path in zip(results, paths):
                with open(path, "rb") as file:
                    result.stdout = file.read()
            raise Failure(judge(git, reader, must_serve) or "the output differs")
    else:
        for result, path in zip(results, paths):
            with open(path, "rb") as file:
                result.stdout = file.read()
        if problem := judge(git, reader, must_serve):
            raise Failure(problem)
    for path in paths:
        os.unlink(path)
    if reader.left_behind:
        raise Failure("a process is left behind")
    return reader.status


def same_content(left, right):
    if os.path.getsize(left) != os.path.getsize(right):
        return False
    with open(left, "rb") as one, open(right, "rb") as other:
        while chunk := one.read(1 << 22):
            if chunk != other.read(1 << 22):
                return False
    return True


def borrow(suite, repository, name):
    """A repository that uses the objects of another."""
    directory = suite.scratch(name)
    suite.git(["init", "-q", directory], suite.directory)
    objects = suite.git(["rev-parse", "--path-format=absolute", "--git-path", "objects"], repository).stdout.decode().strip()
    with open(os.path.join(directory, ".git/objects/info/alternates"), "w") as file:
        file.write(objects + "\n")
    set_head(os.path.join(directory, ".git"), suite.git(["rev-parse", "HEAD"], repository).stdout.decode().strip(), "main")
    mailmap = os.path.join(repository, ".mailmap")
    if os.path.isfile(mailmap) and not os.path.islink(mailmap):
        shutil.copy(mailmap, directory)
    return directory


def is_plain(suite, repository):
    """Whether the reader must not leave the repository to git."""
    config = suite.git(["config", "--local", "--list"], repository).stdout.decode()
    git_dir = suite.git(["rev-parse", "--absolute-git-dir"], repository).stdout.decode().strip()
    references = suite.git(["for-each-ref", "refs/notes", "refs/replace"], repository).stdout
    unusual = ("promisor", "extensions.", "log.", "i18n.", "core.bare=true")
    return not (references or os.path.exists(os.path.join(git_dir, "shallow")) or os.path.exists(os.path.join(git_dir, "info/grafts"))
                or any(word in line for line in config.lower().splitlines() for word in unusual))


def cases_of(suite, repository):
    name = os.path.basename(repository.rstrip("/"))
    served = is_plain(suite, repository)
    commits = suite.git(["rev-list", "HEAD"], repository, timeout=TIMEOUT * 5).stdout.split()

    def with_graph(directory, *steps):
        for step in steps:
            wanted = step.encode() + b"\n"
            suite.git(["commit-graph", "write", "--stdin-commits", *(["--split=no-merge"] if len(steps) > 1 else [])], directory, stdin=wanted, timeout=TIMEOUT * 5)

    def in_borrowed(head=None, graph=()):
        directory = borrow(suite, repository, name)
        with_graph(directory, *graph)
        if head:
            set_head(os.path.join(directory, ".git"), head)
        stream_compare(suite, directory, MAIN_VIEW, must_serve=served)
        shutil.rmtree(os.path.dirname(directory))

    def rarely_asks():
        directory = borrow(suite, repository, name)
        share = asked_commits(suite, directory, set(commits))
        if share > 0.01:
            raise Failure(f"asked git about {share:.1%} of {len(commits)} commits")

    source = random.Random(suite.seed)
    newest, older = commits[0].decode(), commits[len(commits) // 50].decode()
    yield Case(f"repositories/{name}/as-it-is", lambda: stream_compare(suite, repository, MAIN_VIEW, must_serve=served))
    yield Case(f"repositories/{name}/HEAD", lambda: stream_compare(suite, repository, MAIN_VIEW_HEAD, must_serve=served))
    yield Case(f"repositories/{name}/borrowed", in_borrowed)
    yield Case(f"repositories/{name}/commit-graph", lambda: in_borrowed(graph=[newest]))
    yield Case(f"repositories/{name}/outdated-commit-graph", lambda: in_borrowed(graph=[older]))
    yield Case(f"repositories/{name}/chain-of-commit-graphs", lambda: in_borrowed(graph=[commits[len(commits) // 2].decode(), older, newest]))
    for number in range(12 if suite.full and len(commits) < SMALL else 2):
        head = source.choice(commits).decode()
        yield Case(f"repositories/{name}/other-head-{number}", lambda head=head, number=number: in_borrowed(head, [older] if number % 2 else []))
    if served and len(commits) < SMALL:
        yield Case(f"repositories/{name}/asks-git-rarely", rarely_asks)
    for args in (["--all", "--"], ["--date-order", "--"], ["--first-parent", "--"], ["-n", "1000", "--"]):
        if len(commits) < SMALL:
            yield Case(f"repositories/{name}/{args[0].strip('-')}", lambda args=args: stream_compare(suite, repository, MAIN_VIEW[:-1] + args))


def cases(suite):
    for repository in suite.repositories:
        yield from cases_of(suite, os.path.abspath(repository))
