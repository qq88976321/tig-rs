"""Layer 2: every small history, and random ones that a seed describes completely."""

import itertools
import os
import random
import shutil

from contract import EMAILS, NAMES, random_mailmap
from harness import MAIN_VIEW, MAIN_VIEW_HEAD
from objects import commit, init, loose_path, object_id, set_head, write, write_loose, write_pack
from odd_commits import DATES, ENCODINGS, HEADERS, IDENTITIES, MESSAGES, prints_undefined
from runner import Case

DAY = 86400
DATE_ORDERS = {
    "rising": [1, 2, 3, 4, 5, 6], "falling": [6, 5, 4, 3, 2, 1], "same": [3, 3, 3, 3, 3, 3], "mixed": [4, 1, 5, 2, 6, 3], "pairs": [2, 2, 1, 1, 3, 3],
}
STORAGES = ("no-graph", "graph", "outdated-graph", "graph-chain")


def parent_lists(earlier):
    return [chosen for count in range(earlier + 1) for chosen in itertools.permutations(range(earlier), count)]


def is_connected(shape):
    reached = {len(shape) - 1}
    for number in range(len(shape) - 1, -1, -1):
        if number not in reached:
            return False
        reached.update(shape[number])
    return True


def all_shapes(size):
    """All histories of `size` commits: for each commit the parents, in order, among the earlier ones."""
    return [shape for shape in itertools.product(*map(parent_lists, range(size))) if is_connected(shape)]


def shapes_with_repeated_parents():
    lists = [[()], [(0, 0)], [(1, 1), (0, 1, 0), (1, 0, 1), (0, 0, 1), (1, 1, 0), (1, 0, 0)], [(2, 2), (2, 0, 2), (2, 1, 1), (0, 2, 0)]]
    return [shape for size in (2, 3, 4) for shape in itertools.product(*lists[:size]) if is_connected(shape)]


def random_shapes(size, count):
    source = random.Random(size)
    lists = [parent_lists(earlier) for earlier in range(size)]
    found = set()
    while len(found) < count:
        shape = tuple(source.choice(choices) for choices in lists)
        if is_connected(shape):
            found.add(shape)
    return sorted(found)


def commits_of(shape, order, cache):
    names = []
    for number, parents in enumerate(shape):
        date = 1000000000 + DATE_ORDERS[order][number] * 60
        content = commit([names[parent] for parent in parents], committer=b"C <c@example.net> %d +0000" % date, message=b"%d\n" % number)
        if content not in cache:
            cache[content] = object_id("commit", content)
        names.append(cache[content])
    return names


def small_histories(suite):
    shapes = {size: all_shapes(size) for size in range(1, 6)}
    selected = [shape for size in range(1, 5) for shape in shapes[size]] + shapes_with_repeated_parents()
    selected += shapes[5] if suite.full else random.Random(5).sample(shapes[5], 400)
    selected += random_shapes(6, 5000 if suite.full else 100)
    selected = list(dict.fromkeys(selected))

    def build(order, storage):
        def write_all(directory):
            git_dir = init(directory)
            cache, by_age = {}, {}
            for shape in selected:
                for age, name in enumerate(commits_of(shape, order, cache)):
                    by_age.setdefault(age, set()).add(name)
            write_pack(suite, directory, list(cache))
            set_head(git_dir, next(iter(cache.values())), "main")
            layers = {"no-graph": [], "graph": [6], "outdated-graph": [2], "graph-chain": [1, 3, 6]}[storage]
            for layer in layers:
                wanted = "".join(name + "\n" for age in range(layer) for name in sorted(by_age.get(age, ())))
                split = ["--split=no-merge"] if storage == "graph-chain" else []
                suite.git(["commit-graph", "write", "--stdin-commits", *split], directory, stdin=wanted.encode())
        return write_all

    def compare(shape, order, storage):
        directory = suite.copy_of(f"small histories {order} {storage}", build(order, storage))
        set_head(os.path.join(directory, ".git"), commits_of(shape, order, {})[-1])
        suite.compare(directory)

    for order in DATE_ORDERS if suite.full else ("falling", "same", "mixed"):
        for storage in STORAGES:
            for shape in selected:
                text = ",".join(".".join(str(parent) for parent in parents) or "-" for parents in shape)
                yield Case(f"small/{order}/{storage}/{text}", lambda shape=shape, order=order, storage=storage: compare(shape, order, storage))


class RandomHistory:
    """A repository of which everything is chosen by `seed`."""

    def __init__(self, suite, seed):
        self.suite, self.seed, self.source = suite, seed, random.Random(seed)
        pick = self.source
        self.odd = pick.random() < 0.5
        self.graph = pick.choice(["none", "none", "all", "partial", "chain", "chain", "changed-paths", "version-1", "in-alternate", "tig-cache"])
        self.storage = pick.choice(["loose", "pack", "packs", "deltas", "mixed", "multi-pack-index", "alternate"])
        self.commits, self.names, self.parents = [], [], []
        self.environment = {}
        self.is_incomplete = False

    def ident(self, date):
        pick = self.source
        if self.odd and pick.random() < 0.1:
            return pick.choice(list(IDENTITIES.values()))
        zone = pick.choice([b"+0000", b"+0200", b"-0730", b"+0545", b"-0000"])
        if self.odd and self.graph == "none" and pick.random() < 0.05:
            return b"A <a@example.net>" + pick.choice(list(DATES.values()))
        name = pick.choice(NAMES + [b"Someone Else"] * 10)
        return name + b" <" + pick.choice(EMAILS) + b"> %d " % max(0, date) + zone

    def message(self):
        pick = self.source
        if self.odd and pick.random() < 0.2:
            return pick.choice([message for message in MESSAGES.values() if len(message) < 100000])
        words = [bytes(pick.choices(b"abcdefghijklmnopqrstuvwxyz", k=pick.randrange(1, 12))) for _ in range(pick.randrange(1, 14))]
        return pick.choice([b" ", b" ", b" ", b"\n"]).join(words) + pick.choice([b"\n", b"\n\nbody\n", b"\n\nlonger body\n\nTrailer: x\n", b""])

    def headers(self):
        pick = self.source
        if self.odd and pick.random() < 0.15:
            return pick.choice([header for header in HEADERS.values() if len(header) < 100000])
        if self.odd and pick.random() < 0.1:
            return b"encoding " + pick.choice(ENCODINGS).encode() + b"\n"
        return b""

    def choose_parents(self, merges, roots, reach):
        pick, number = self.source, len(self.names)
        if not number or pick.random() < roots:
            return []
        count = 1
        if pick.random() < merges:
            count = pick.choice([2, 2, 2, 2, 3, 4, 9])
        nearby = range(max(0, number - reach), number)
        chosen = pick.sample(nearby, min(count, len(nearby)))
        if pick.random() < 0.6 and number - 1 not in chosen:
            chosen[0] = number - 1
        return chosen

    def generate(self):
        pick = self.source
        size = pick.choice([1, 2, 5, 20, 60, 150, 400] + ([3000] if self.suite.full else []))
        merges, roots, reach = pick.choice([0, 0.1, 0.4, 0.9]), pick.choice([0, 0, 0.02, 0.2]), pick.choice([2, 5, 20, 1000])
        disorder = pick.choice([0, 1, DAY, 100 * DAY])
        date = 1000000000
        for _ in range(size):
            parents = self.choose_parents(merges, roots, reach)
            date += pick.choice([0, 1, 60, DAY])
            ids = [self.names[parent] for parent in parents]
            author, committer = self.ident(date + pick.randrange(-DAY, DAY)), self.ident(date + pick.randint(-disorder, disorder))
            message = self.message()
            content = commit(ids, author, committer, message, self.headers())
            if prints_undefined(content):
                content = commit(ids, author, committer, message)
            self.commits.append(content)
            self.names.append(object_id("commit", content))
            self.parents.append(parents)

    def store(self, directory, git_dir):
        pick, suite = self.source, self.suite
        if self.storage in ("loose", "mixed", "alternate"):
            packed = 0 if self.storage == "loose" else len(self.commits) // 2
            write_pack(suite, directory, list(dict.fromkeys(self.commits[:packed])))
            for content in self.commits[packed:]:
                write_loose(git_dir, content)
        else:
            parts = 1 if self.storage in ("pack", "deltas") else pick.randrange(2, 5)
            for part in range(parts):
                write_pack(suite, directory, list(dict.fromkeys(self.commits[part::parts])))
        if self.storage == "deltas":
            write(os.path.join(git_dir, "refs/heads/all"), self.names[-1] + "\n")
            suite.git(["repack", "-adfkq", "--depth=50"], directory)
        if self.storage == "multi-pack-index":
            suite.git(["multi-pack-index", "write"], directory)

    def write_graph(self, directory, git_dir):
        if self.graph == "none":
            return
        size, options, environment = len(self.names), [], {}
        steps = [size]
        if self.graph in ("partial", "tig-cache"):
            steps = [max(1, self.source.randrange(size + 1))]
        if self.graph == "chain":
            steps = sorted({max(1, self.source.randrange(size + 1)) for _ in range(4)})
            options = ["--split=no-merge"]
        if self.graph == "changed-paths":
            options = ["--changed-paths"]
        if self.graph == "tig-cache":
            objects = os.path.join(os.path.dirname(directory), "cache", "objects")
            os.makedirs(os.path.join(objects, "info"))
            os.makedirs(os.path.join(objects, "pack"))
            self.environment["GIT_ALTERNATE_OBJECT_DIRECTORIES"] = objects
            environment = self.environment
            options = ["--split", "--object-dir=" + objects]
        config = ["-c", "commitGraph.generationVersion=1"] if self.graph == "version-1" else []
        # The empty tree has to exist for --changed-paths.
        self.suite.git(["hash-object", "-t", "tree", "-w", "--stdin"], directory)
        for step in steps:
            wanted = "".join(name + "\n" for name in self.names[:step]).encode()
            command = [*config, "commit-graph", "write", "--stdin-commits", *options]
            result = self.suite.git(command, directory, env=environment, stdin=wanted, check=False, timeout=10)
            if result.status is None:
                # Git 2.34 does not finish with some malformed dates; the history is tested without.
                for parent, _, files in os.walk(os.path.dirname(directory)):
                    for name in files:
                        if name.endswith(".lock"):
                            os.unlink(os.path.join(parent, name))
                return
            if result.status != 0:
                raise RuntimeError(f"git {' '.join(command)}: {result.stderr!r}")

    def move_to_alternate(self, directory, git_dir):
        other = init(os.path.join(os.path.dirname(directory), "other"))
        for name in os.listdir(os.path.join(git_dir, "objects")):
            if name != "info":
                target = os.path.join(other, "objects", name)
                shutil.rmtree(target, ignore_errors=True)
                shutil.move(os.path.join(git_dir, "objects", name), target)
        os.mkdir(os.path.join(git_dir, "objects/pack"))
        write(os.path.join(git_dir, "objects/info/alternates"), self.source.choice(["../../../other/.git/objects\n", os.path.join(other, "objects") + "\n"]))
        if self.graph == "in-alternate":
            shutil.rmtree(os.path.join(other, "objects/info"))
            shutil.move(os.path.join(git_dir, "objects/info"), os.path.join(other, "objects/info"))
            os.mkdir(os.path.join(git_dir, "objects/info"))
            shutil.move(os.path.join(other, "objects/info/alternates"), os.path.join(git_dir, "objects/info/alternates"))

    def choose_head(self, directory, git_dir):
        pick = self.source
        head = self.names[-1] if pick.random() < 0.7 else pick.choice(self.names)
        kind = pick.choice(["branch", "detached", "packed", "nested"])
        set_head(git_dir, head, {"detached": None, "nested": "topic"}.get(kind, "main"))
        for number, name in enumerate(pick.sample(self.names, min(5, len(self.names)))):
            write(os.path.join(git_dir, "refs/tags", f"tag{number}"), name + "\n")
        if kind == "packed":
            self.suite.git(["pack-refs", "--all"], directory)

    def build(self, directory):
        git_dir = init(directory)
        self.generate()
        self.store(directory, git_dir)
        self.write_graph(directory, git_dir)
        if self.storage == "alternate" or self.graph == "in-alternate":
            self.move_to_alternate(directory, git_dir)
        self.choose_head(directory, git_dir)
        if self.source.random() < 0.5:
            write(os.path.join(directory, ".mailmap"), random_mailmap(self.source))
        if self.source.random() < 0.05:
            self.lose_a_commit(directory, git_dir)

    def lose_a_commit(self, directory, git_dir):
        name = self.source.choice(self.names)
        path = loose_path(git_dir, name)
        if os.path.exists(path):
            history = self.suite.git(["rev-list", "HEAD"], directory, env=self.environment).stdout.decode().split()
            os.unlink(path)
            is_lost = self.suite.git(["cat-file", "-e", name], directory, env=self.environment, check=False).status != 0
            self.is_incomplete = is_lost and name in history


def compare_random(suite, seed):
    directory = suite.scratch()
    history = RandomHistory(suite, seed)
    try:
        history.build(directory)
        args = history.source.choice([MAIN_VIEW, MAIN_VIEW_HEAD])
        # Git can end a history where a commit is missing as if it were complete, with status 0.  The
        # reader need not support that, but a commit that is not in the history must not matter.
        suite.compare(directory, args, env=history.environment, must_serve=not history.is_incomplete, unchanged=os.path.dirname(directory))
    finally:
        if not suite.keep:
            shutil.rmtree(os.path.dirname(directory))


def random_histories(suite):
    first = suite.seed
    for seed in range(first, first + (4000 if suite.full else 400)):
        yield Case(f"random/seed-{seed}", lambda seed=seed: compare_random(suite, seed))


def cases(suite):
    yield from small_histories(suite)
    yield from random_histories(suite)
