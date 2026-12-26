"""Create a repository for the screen tests: `make_repository.py odd|crossing|octopus|roots|linear=N DIRECTORY`."""

import os
import random
import re
import shutil
import sys

sys.dont_write_bytecode = True

from contract import ENDS_THE_HISTORY, GIT_FAILS, PARENTS  # noqa: E402
from harness import Suite  # noqa: E402
from objects import EMPTY_TREE, commit, init, object_id, set_head, write_loose, write_pack  # noqa: E402
from odd_commits import BASE, odd_commits, prints_undefined  # noqa: E402


def odd_history():
    contents, parents = list(BASE), PARENTS[:1]
    first = b"parent " + PARENTS[0].encode() + b"\n"
    for name, content in odd_commits(PARENTS).items():
        if len(content) > 100000 or GIT_FAILS.search(name) or ENDS_THE_HISTORY.search(name) or prints_undefined(content):
            continue
        # Tig shows the time that has passed since dates in the future.
        if re.search(r"date/(2\^|30|300|9)", name):
            continue
        content = content.replace(first, b"parent " + parents[0].encode() + b"\n", 1)
        contents.append(content)
        parents = [object_id("commit", content)]
    return contents


def shaped_history(shape):
    source, contents, names = random.Random(shape), [], []
    for number in range(300):
        nearby = names[-12:]
        count = {"crossing": source.choice([1, 2, 2]), "octopus": source.choice([1, 1, 3, 7]), "roots": source.choice([0, 1, 2, 2, 2])}[shape]
        parents = source.sample(nearby, min(count, len(nearby)))
        if names and names[-1] not in parents and (parents or number % 10):
            parents = [names[-1], *parents]
        when = b"C <c@example.net> %d +0000" % (1000000000 + number * 1000 + source.randrange(20000))
        contents.append(commit(parents, author=when, committer=when, message=b"commit %d\n" % number))
        names.append(object_id("commit", contents[-1]))
    return contents


def linear_history(count):
    contents, parents = [], []
    for number in range(count):
        when = b"C <c@example.net> %d +0000" % (1000000000 + number)
        contents.append(commit(parents, author=when, committer=when, message=b"commit %d\n" % number))
        parents = [object_id("commit", contents[-1])]
    return contents


def make_repository(suite, kind, directory):
    if kind.startswith("linear="):
        contents = linear_history(int(kind.partition("=")[2]))
    else:
        contents = odd_history() if kind == "odd" else shaped_history(kind)
    git_dir = init(directory)
    write_loose(git_dir, b"", "tree")
    write_pack(suite, directory, contents)
    set_head(git_dir, object_id("commit", contents[-1]), "main")
    assert object_id("tree", b"") == EMPTY_TREE


def main():
    kind, directory = sys.argv[1:]
    scratch = os.path.abspath(directory) + ".scratch"
    os.makedirs(scratch)
    try:
        make_repository(Suite(os.environ["HISTORY_READER_REAL_GIT"], None, scratch), kind, os.path.abspath(directory))
    finally:
        shutil.rmtree(scratch)


if __name__ == "__main__":
    main()
