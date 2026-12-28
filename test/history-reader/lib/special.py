"""Layer 3: repositories, settings and variables that can change what git prints."""

import os
import random
import shutil
import zlib

from contract import small_history
from harness import MAIN_VIEW, MAIN_VIEW_HEAD
from objects import EMPTY_TREE, commit, init, loose_path, object_id, set_head, write, write_loose, write_pack
from odd_commits import DATES
from runner import Case, Skipped

SPECIAL = []


def special(name, served=False, changes=False, since=(0, 0)):
    """Register a function that prepares a `Repository` and returns arguments for `Suite.compare`.

    `served`: the reader must not leave it to git.  `changes`: git prints something else than
    before, which is checked, as the case would be worthless otherwise.  `since`: the first version
    of git that knows the feature."""
    def register(prepare):
        SPECIAL.append((name, prepare, served, changes, since))
        return prepare
    return register


class Repository:
    def __init__(self, suite, path):
        self.suite, self.path, self.git_dir = suite, path, os.path.join(path, ".git")

    def git(self, *args, **options):
        return self.suite.git(args, options.pop("cwd", self.path), **options).stdout.decode().strip()

    def file(self, *names):
        return os.path.join(self.path, *names)

    def write(self, name, content):
        os.makedirs(os.path.dirname(self.file(name)), exist_ok=True)
        write(self.file(name), content)
        return self.file(name)

    def config(self, text, name=".git/config"):
        with open(self.file(name), "ab") as file:
            file.write(text.encode() + b"\n")

    def home(self, name, content):
        """A file in a home directory of its own; returns the variables for it."""
        home = os.path.join(os.path.dirname(self.path), "home")
        os.makedirs(os.path.dirname(os.path.join(home, name)), exist_ok=True)
        write(os.path.join(home, name), content)
        return {"HOME": home}

    def beside(self, name):
        return os.path.join(os.path.dirname(self.path), name)

    def packed(self):
        self.git("repack", "-adq")
        self.git("pack-refs", "--all")
        return self

    def loosened(self):
        """All objects as files."""
        self.git("repack", "-adq")
        packs = os.path.join(self.git_dir, "objects/pack")
        contents = []
        for name in os.listdir(packs):
            if name.endswith(".pack"):
                with open(os.path.join(packs, name), "rb") as file:
                    contents.append(file.read())
        shutil.rmtree(packs)
        os.mkdir(packs)
        for content in contents:
            self.git("unpack-objects", "-q", stdin=content)
        return self

    def object_file(self, name="HEAD~7"):
        return loose_path(self.git_dir, self.git("rev-parse", name))

    def only_pack(self, kind=".pack"):
        directory = os.path.join(self.git_dir, "objects/pack")
        return os.path.join(directory, next(name for name in sorted(os.listdir(directory)) if name.endswith(kind)))

    def graph(self, *options):
        self.git("commit-graph", "write", "--reachable", *options)
        return os.path.join(self.git_dir, "objects/info/commit-graph")


OTHER_MAILMAP = "Other Name <other@example.org> <a2@example.net>\n"


def overwrite(path, content):
    os.chmod(path, 0o644)
    write(path, content)


def read(path):
    with open(path, "rb") as file:
        return file.read()


# Places in ordinary repositories

@special("place/branch", served=True)
def _(repo):
    return {}


@special("place/detached", served=True, changes=True)
def _(repo):
    repo.git("checkout", "-q", "--detach", "HEAD~3")


@special("place/subdirectory", served=True)
def _(repo):
    repo.write("some/directory/.mailmap", "Wrong <wrong@example.org> <a0@example.net>\n")
    return {"cwd": repo.file("some/directory")}


@special("place/linked-worktree", served=True, changes=True)
def _(repo):
    repo.git("worktree", "add", "-q", repo.beside("linked"), "side")
    write(os.path.join(repo.beside("linked"), ".mailmap"), OTHER_MAILMAP)
    return {"cwd": repo.beside("linked")}


@special("place/linked-worktree-subdirectory-detached", served=True, changes=True)
def _(repo):
    repo.packed().git("worktree", "add", "-q", "--detach", repo.beside("linked"), "HEAD~2")
    repo.graph()
    os.makedirs(os.path.join(repo.beside("linked"), "a/b"))
    return {"cwd": os.path.join(repo.beside("linked"), "a/b")}


@special("place/main-worktree-of-several", served=True)
def _(repo):
    repo.git("worktree", "add", "-q", repo.beside("linked"), "side")


@special("place/path-with-spaces-and-letters", served=True)
def _(repo):
    shutil.move(repo.path, repo.beside("ein Büro 作者"))
    return {"cwd": repo.beside("ein Büro 作者")}


@special("place/path-with-newline-and-quotes")
def _(repo):
    shutil.move(repo.path, repo.beside("a\n\"b\":c"))
    return {"cwd": repo.beside("a\n\"b\":c")}


@special("place/path-through-link")
def _(repo):
    os.symlink(repo.path, repo.beside("link"))
    return {"cwd": repo.beside("link")}


@special("place/inside-git-directory")
def _(repo):
    return {"cwd": repo.git_dir}


@special("place/inside-objects")
def _(repo):
    return {"cwd": os.path.join(repo.git_dir, "objects")}


@special("place/separate-git-directory")
def _(repo):
    repo.git("init", "-q", "--separate-git-dir", repo.beside("elsewhere"))


@special("place/git-directory-is-a-link")
def _(repo):
    shutil.move(repo.git_dir, repo.beside("elsewhere"))
    os.symlink(repo.beside("elsewhere"), repo.git_dir)


@special("place/submodule")
def _(repo):
    repo.git("-c", "protocol.file.allow=always", "submodule", "--quiet", "add", repo.path, "module")
    return {"cwd": repo.file("module")}


@special("place/not-a-repository")
def _(repo):
    os.mkdir(repo.beside("empty"))
    return {"cwd": repo.beside("empty")}


@special("place/broken-gitfile")
def _(repo):
    os.mkdir(repo.beside("empty"))
    write(os.path.join(repo.beside("empty"), ".git"), "gitdir: nowhere\n")
    return {"cwd": repo.beside("empty")}


@special("place/repository-in-repository", changes=True)
def _(repo):
    inner = repo.file("inner")
    git_dir = init(inner)
    set_head(git_dir, write_loose(git_dir, commit(message="inner\n")), "main")
    return {"cwd": inner}


@special("place/worktree-of-another-directory", changes=True)
def _(repo):
    repo.git("config", "core.worktree", repo.beside("tree"))
    os.mkdir(repo.beside("tree"))
    write(os.path.join(repo.beside("tree"), ".mailmap"), OTHER_MAILMAP)
    return {"cwd": repo.beside("tree"), "env": {"GIT_DIR": repo.git_dir}}


@special("place/removed-index-and-files", served=True)
def _(repo):
    os.unlink(repo.file(".git/index"))
    os.unlink(repo.file("file1"))


# References

@special("refs/packed", served=True)
def _(repo):
    repo.packed()


@special("refs/loose-in-front-of-packed", served=True, changes=True)
def _(repo):
    repo.packed().git("commit", "-q", "--allow-empty", "-m", "newer than the packed reference")


@special("refs/nested-branch", served=True)
def _(repo):
    repo.git("checkout", "-q", "-b", "topic/nested/Ünï")


@special("refs/packed-nested-branch", served=True)
def _(repo):
    repo.git("checkout", "-q", "-b", "topic/nested")
    repo.git("pack-refs", "--all", "--prune")


@special("refs/many", served=True)
def _(repo):
    head = repo.git("rev-parse", "HEAD")
    repo.git("update-ref", "--stdin", stdin="".join(f"create refs/tags/t{number} {head}\n" for number in range(3000)).encode())
    repo.git("pack-refs", "--all")


@special("refs/annotated-tag-and-stash", served=True)
def _(repo):
    repo.git("tag", "-a", "-m", "tag", "annotated")
    repo.write("file1", "changed\n")
    repo.git("stash", "-q")


@special("refs/unborn")
def _(repo):
    repo.git("checkout", "-q", "--orphan", "unborn")


@special("refs/unborn-in-empty-repository")
def _(repo):
    init(repo.beside("empty"))
    return {"cwd": repo.beside("empty")}


@special("refs/no-head-file")
def _(repo):
    os.unlink(repo.file(".git/HEAD"))


@special("refs/head-is-a-link")
def _(repo):
    os.unlink(repo.file(".git/HEAD"))
    os.symlink("refs/heads/main", repo.file(".git/HEAD"))


@special("refs/head-to-remote-branch", changes=True)
def _(repo):
    repo.git("update-ref", "refs/remotes/origin/main", "HEAD~4")
    write(repo.file(".git/HEAD"), "ref: refs/remotes/origin/main\n")


@special("refs/chain-of-symbolic", changes=True)
def _(repo):
    repo.git("symbolic-ref", "refs/heads/second", "refs/heads/side")
    write(repo.file(".git/HEAD"), "ref: refs/heads/second\n")


@special("refs/symbolic-loop")
def _(repo):
    write(repo.file(".git/refs/heads/a"), "ref: refs/heads/b\n")
    write(repo.file(".git/refs/heads/b"), "ref: refs/heads/a\n")
    write(repo.file(".git/HEAD"), "ref: refs/heads/a\n")


for name, content in {"empty": "", "garbage": "garbage\n", "short": "1234\n", "zero": "0" * 40 + "\n", "missing": "1" * 40 + "\n", "tree": EMPTY_TREE + "\n",
                      "spaces": "ref:    refs/heads/side   \n", "no-newline": "ref: refs/heads/side", "no-space": "ref:refs/heads/side\n", "outside": "ref: ../../outside\n",
                      "odd-branch": "ref: refs/heads/a..b\n", "carriage-return": "ref: refs/heads/side\r\n", "two-lines": "ref: refs/heads/side\nmore\n"}.items():
    @special(f"refs/head-contains-{name}")
    def _(repo, content=content):
        write(repo.file(".git/HEAD"), content)

    @special(f"refs/branch-contains-{name}")
    def _(repo, content=content):
        write(repo.file(".git/refs/heads/main"), content)


for name, change in {"trailing-text": lambda head: head + " text\n", "trailing-spaces": lambda head: head + "  \n", "capitals": lambda head: head.upper() + "\n",
                     "no-newline": lambda head: head, "leading-space": lambda head: " " + head + "\n", "too-long": lambda head: head + "00\n"}.items():
    @special(f"refs/head-with-{name}")
    def _(repo, change=change):
        write(repo.file(".git/HEAD"), change(repo.git("rev-parse", "HEAD~2")))

    @special(f"refs/branch-with-{name}")
    def _(repo, change=change):
        write(repo.file(".git/refs/heads/main"), change(repo.git("rev-parse", "HEAD~2")))


@special("refs/head-to-tag-object")
def _(repo):
    repo.git("tag", "-a", "-m", "tag", "annotated", "HEAD~2")
    write(repo.file(".git/HEAD"), repo.git("rev-parse", "annotated") + "\n")


@special("refs/branch-named-head")
def _(repo):
    write(repo.file(".git/refs/heads/HEAD"), repo.git("rev-parse", "HEAD~2") + "\n")
    write(repo.file(".git/refs/HEAD"), repo.git("rev-parse", "HEAD~2") + "\n")
    return {"args": MAIN_VIEW_HEAD}


@special("refs/file-named-head")
def _(repo):
    repo.write("HEAD", "a file\n")
    return {"args": MAIN_VIEW_HEAD}


@special("refs/broken-other-branch")
def _(repo):
    write(repo.file(".git/refs/heads/broken"), "garbage\n")


for name, change in {"garbage": lambda text: b"garbage\n" + text, "no-header": lambda text: text.partition(b"\n")[2], "truncated": lambda text: text[:-20], "no-newline": lambda text: text[:-1],
                     "wrong-order": lambda text: b"\n".join(text.rstrip().split(b"\n")[::-1]) + b"\n", "carriage-returns": lambda text: text.replace(b"\n", b"\r\n"), "empty": lambda text: b""}.items():
    @special(f"refs/packed-refs-{name}")
    def _(repo, change=change):
        path = repo.packed().file(".git/packed-refs")
        write(path, change(read(path)))


@special("refs/reftable", since=(2, 45))
def _(repo):
    repo.git("init", "-q", "--ref-format=reftable", repo.beside("other"))
    repo.git("fetch", "-q", repo.path, "main", cwd=repo.beside("other"))
    repo.git("reset", "-q", "--hard", "FETCH_HEAD", cwd=repo.beside("other"))
    return {"cwd": repo.beside("other")}


@special("refs/reftable-linked-worktree", since=(2, 45))
def _(repo):
    _reftable = repo.beside("other")
    repo.git("init", "-q", "--ref-format=reftable", _reftable)
    repo.git("fetch", "-q", repo.path, "main", cwd=_reftable)
    repo.git("reset", "-q", "--hard", "FETCH_HEAD", cwd=_reftable)
    repo.git("worktree", "add", "-q", "--detach", repo.beside("linked"), "HEAD~3", cwd=_reftable)
    return {"cwd": repo.beside("linked")}


# Objects and commit-graphs

@special("storage/loose", served=True)
def _(repo):
    repo.loosened()


@special("storage/loose-and-packs", served=True, changes=True)
def _(repo):
    repo.packed()
    for number in range(3):
        repo.git("commit", "-q", "--allow-empty", "-m", f"loose {number}")
        if number:
            repo.git("repack", "-dq")
    repo.git("commit", "-q", "--allow-empty", "-m", "last")


@special("storage/loose-uncompressed", served=True, changes=True)
def _(repo):
    repo.git("-c", "core.looseCompression=0", "commit", "-q", "--allow-empty", "-m", "not compressed " + "x" * 9000)


for name, options in {"complete": [], "changed-paths": ["--changed-paths"], "chain-of-one": ["--split"]}.items():
    @special(f"storage/commit-graph-{name}", served=True)
    def _(repo, options=options):
        repo.graph(*options)


@special("storage/commit-graph-outdated", served=True, changes=True)
def _(repo):
    repo.graph()
    for number in range(3):
        repo.git("commit", "-q", "--allow-empty", "-m", f"newer {number}")


@special("storage/commit-graph-chain", served=True, changes=True)
def _(repo):
    for number in range(5):
        repo.graph("--split=no-merge")
        repo.git("commit", "-q", "--allow-empty", "-m", f"newer {number}")


@special("storage/commit-graph-and-chain", served=True, changes=True)
def _(repo):
    repo.graph()
    complete = read(repo.file(".git/objects/info/commit-graph"))
    repo.git("commit", "-q", "--allow-empty", "-m", "newer")
    repo.graph("--split")
    write(repo.file(".git/objects/info/commit-graph"), complete)


@special("storage/commit-graph-after-rewriting-history", served=True, changes=True)
def _(repo):
    repo.graph()
    repo.git("reset", "-q", "--hard", "HEAD~5")
    repo.git("commit", "-q", "--allow-empty", "-m", "instead")


def tig_cache(repo, *options):
    cache = repo.beside("cache/objects")
    os.makedirs(os.path.join(cache, "info"))
    os.makedirs(os.path.join(cache, "pack"))
    environment = {"GIT_ALTERNATE_OBJECT_DIRECTORIES": cache}
    repo.git("commit-graph", "write", "--reachable", "--split", "--no-progress", "--object-dir=" + cache, *options, env=environment)
    return environment


@special("storage/tig-cache", served=True)
def _(repo):
    return {"env": tig_cache(repo)}


@special("storage/tig-cache-outdated", served=True, changes=True)
def _(repo):
    environment = tig_cache(repo)
    repo.git("commit", "-q", "--allow-empty", "-m", "newer")
    return {"env": environment}


@special("storage/tig-cache-from-linked-worktree", served=True, changes=True)
def _(repo):
    environment = tig_cache(repo)
    repo.git("worktree", "add", "-q", repo.beside("linked"), "side")
    return {"env": environment, "cwd": repo.beside("linked")}


@special("storage/tig-cache-deleted", served=True)
def _(repo):
    environment = tig_cache(repo)
    shutil.rmtree(repo.beside("cache"))
    return {"env": environment}


@special("storage/tig-cache-after-other-alternate", served=True)
def _(repo):
    environment = tig_cache(repo)
    os.makedirs(repo.beside("another/pack"))
    return {"env": {"GIT_ALTERNATE_OBJECT_DIRECTORIES": repo.beside("another") + ":" + environment["GIT_ALTERNATE_OBJECT_DIRECTORIES"]}}


@special("storage/alternate-in-quotes")
def _(repo):
    shutil.move(repo.file(".git/objects"), repo.beside("a:\"b\tc"))
    os.makedirs(repo.file(".git/objects/pack"))
    return {"env": {"GIT_ALTERNATE_OBJECT_DIRECTORIES": '"' + repo.beside('a:\\"b\\tc') + '":relative'}}


@special("storage/alternate-relative-to-current-directory")
def _(repo):
    shutil.move(repo.file(".git/objects"), repo.beside("elsewhere"))
    os.makedirs(repo.file(".git/objects/pack"))
    os.makedirs(repo.file("deep/er"))
    return {"cwd": repo.file("deep/er"), "env": {"GIT_ALTERNATE_OBJECT_DIRECTORIES": "../../../elsewhere"}}


@special("storage/alternate-relative-to-top-directory")
def _(repo):
    shutil.move(repo.file(".git/objects"), repo.beside("elsewhere"))
    os.makedirs(repo.file(".git/objects/pack"))
    os.makedirs(repo.file("deep/er"))
    return {"cwd": repo.file("deep/er"), "env": {"GIT_ALTERNATE_OBJECT_DIRECTORIES": "../elsewhere"}}


@special("storage/clone-with-alternate")
def _(repo):
    repo.packed().git("clone", "-q", "--shared", repo.path, repo.beside("clone"))
    repo.graph()
    repo.git("commit", "-q", "--allow-empty", "-m", "newer", cwd=repo.beside("clone"))
    return {"cwd": repo.beside("clone")}


@special("storage/chain-of-alternates")
def _(repo):
    previous = repo.path
    for number in range(4):
        repo.git("clone", "-q", "--shared", previous, repo.beside(f"clone{number}"))
        previous = repo.beside(f"clone{number}")
    return {"cwd": previous}


@special("storage/alternates-with-comment-and-missing")
def _(repo):
    shutil.move(repo.file(".git/objects"), repo.beside("elsewhere"))
    os.makedirs(repo.file(".git/objects/info"))
    write(repo.file(".git/objects/info/alternates"), "# comment\n/no/such/directory\n\n../../../elsewhere")


@special("storage/alternate-of-itself")
def _(repo):
    write(repo.file(".git/objects/info/alternates"), repo.file(".git/objects") + "\n")


for name, options in {"index-version-1": ["--index-version=1"], "large-offsets": ["--index-version=2,0x40"]}.items():
    @special(f"storage/{name}")
    def _(repo, options=options):
        path = repo.packed().only_pack()
        os.unlink(path.replace(".pack", ".idx"))
        repo.git("index-pack", *options, path)


@special("storage/deltas-by-name")
def _(repo):
    for number in range(30):
        repo.git("commit", "-q", "--allow-empty", "-m", "similar\n\n" + "the same text again and again\n" * 50 + str(number))
    repo.git("-c", "repack.useDeltaBaseOffset=false", "repack", "-adfq", "--depth=50", "--window=50")


@special("storage/multi-pack-index")
def _(repo):
    repo.packed().git("commit", "-q", "--allow-empty", "-m", "x")
    repo.git("repack", "-dq")
    repo.git("multi-pack-index", "write")


@special("storage/multi-pack-index-damaged")
def _(repo):
    repo.packed().git("multi-pack-index", "write")
    overwrite(repo.file(".git/objects/pack/multi-pack-index"), b"MIDX" + bytes(100))


@special("storage/bitmaps-and-keep", served=True)
def _(repo):
    repo.git("repack", "-adbq")
    write(repo.only_pack().replace(".pack", ".keep"), "")


@special("storage/other-files-between-packs", served=True)
def _(repo):
    repo.packed()
    for name in ("tmp_pack_x", "pack-1234.pack", "pack-5678.idx.old", "README"):
        write(repo.file(".git/objects/pack", name), "x")


@special("storage/pruned-commit-outside-the-history", served=True)
def _(repo):
    """Usual after `git gc`: an old commit that nothing refers to, without its parent."""
    parent = write_loose(repo.git_dir, commit(message=b"pruned\n"))
    write_loose(repo.git_dir, commit([parent], message=b"left behind\n"))
    os.unlink(loose_path(repo.git_dir, parent))


@special("storage/commit-graph-of-more-than-is-there")
def _(repo):
    """The graph knows commits which have been deleted."""
    repo.loosened().graph()
    os.unlink(repo.object_file("HEAD~4"))


@special("storage/commit-graph-of-another-repository")
def _(repo):
    other = init(repo.beside("other"))
    set_head(other, write_loose(other, commit()), "main")
    repo.git("commit-graph", "write", "--reachable", cwd=repo.beside("other"))
    shutil.copy(os.path.join(other, "objects/info/commit-graph"), repo.file(".git/objects/info/commit-graph"))


@special("storage/commit-graph-without-access")
def _(repo):
    os.chmod(repo.graph(), 0)


@special("storage/objects-without-access")
def _(repo):
    os.chmod(repo.loosened().object_file(), 0)


@special("storage/commit-graph-chain-without-a-file")
def _(repo):
    repo.graph("--split=no-merge")
    first = os.listdir(repo.file(".git/objects/info/commit-graphs"))
    repo.git("commit", "-q", "--allow-empty", "-m", "newer")
    repo.graph("--split=no-merge")
    os.unlink(repo.file(".git/objects/info/commit-graphs", next(name for name in first if name.endswith(".graph"))))


for name, content in {"empty": b"", "garbage": b"garbage\n", "missing": b"1" * 40 + b"\n", "short": b"1234\n"}.items():
    @special(f"storage/commit-graph-chain-{name}")
    def _(repo, content=content):
        repo.graph("--split")
        overwrite(repo.file(".git/objects/info/commit-graphs/commit-graph-chain"), content)


# Notes, replacements, grafts, shallow and partial histories, other formats

def add_notes(repo, ref=None, text="note\nsecond line\n\nlast line"):
    options = ["--ref=" + ref] if ref else []
    for revision in ("HEAD", "HEAD~1", "HEAD~5"):
        repo.git("notes", *options, "add", "-m", text, revision)


@special("notes/default", changes=True)
def _(repo):
    add_notes(repo)


@special("notes/default-packed", changes=True)
def _(repo):
    add_notes(repo)
    repo.packed()


@special("notes/for-older-commits-only", changes=True)
def _(repo):
    repo.git("notes", "add", "-m", "old", "HEAD~9")
    repo.graph()


@special("notes/in-linked-worktree", changes=True)
def _(repo):
    add_notes(repo)
    repo.git("worktree", "add", "-q", "--detach", repo.beside("linked"))
    return {"cwd": repo.beside("linked")}


@special("notes/other-ref")
def _(repo):
    add_notes(repo, "other")


@special("notes/core.notesRef", changes=True)
def _(repo):
    add_notes(repo, "other")
    repo.config("[core]\n\tnotesRef = refs/notes/other")


@special("notes/notes.displayRef", changes=True)
def _(repo):
    add_notes(repo, "other")
    repo.config("[notes]\n\tdisplayRef = refs/notes/*")


@special("notes/notes.displayRef-in-home", changes=True)
def _(repo):
    add_notes(repo, "other")
    return {"env": repo.home(".gitconfig", "[NOTES]\n\tdisplayref = refs/notes/other\n")}


@special("notes/notes.displayRef-of-nothing")
def _(repo):
    repo.config("[notes]\n\tdisplayRef = refs/notes/none")


@special("notes/GIT_NOTES_REF", changes=True)
def _(repo):
    add_notes(repo, "other")
    return {"env": {"GIT_NOTES_REF": "refs/notes/other"}}


@special("notes/GIT_NOTES_DISPLAY_REF", changes=True)
def _(repo):
    add_notes(repo, "other")
    return {"env": {"GIT_NOTES_DISPLAY_REF": "refs/notes/other"}}


@special("notes/latin-1", changes=True)
def _(repo):
    blob = repo.git("hash-object", "-w", "--stdin", stdin=b"R\xe9n\xe9\0after\n")
    repo.git("notes", "add", "-C", blob, "HEAD")


@special("notes/damaged")
def _(repo):
    write(repo.file(".git/refs/heads/keep"), repo.git("rev-parse", "HEAD") + "\n")
    os.makedirs(repo.file(".git/refs/notes"), exist_ok=True)
    write(repo.file(".git/refs/notes/commits"), "1" * 40 + "\n")


@special("notes/many", changes=True)
def _(repo):
    names = repo.git("rev-list", "HEAD").split()
    stream = "".join(f"N inline {name}\ndata 5\nnote\n\n" for name in names)
    repo.git("fast-import", "--quiet", stdin=f"commit refs/notes/commits\ncommitter C <c@example.net> 1 +0000\ndata 0\n{stream}".encode())


def replace_commit(repo, revision="HEAD~3"):
    old = repo.git("rev-parse", revision)
    content = read_commit(repo, revision).replace(b"commit ", b"replaced ", 1)
    repo.git("replace", old, repo.git("hash-object", "-t", "commit", "-w", "--stdin", stdin=content))


def read_commit(repo, revision):
    return repo.suite.git(["cat-file", "commit", revision], repo.path).stdout


@special("replace/commit", changes=True)
def _(repo):
    replace_commit(repo)


@special("replace/newest-commit", changes=True)
def _(repo):
    replace_commit(repo, "HEAD")


@special("replace/with-commit-graph", changes=True)
def _(repo):
    repo.graph()
    replace_commit(repo)


@special("replace/packed", changes=True)
def _(repo):
    replace_commit(repo)
    repo.packed()


@special("replace/parents", changes=True)
def _(repo):
    repo.git("replace", "--graft", "HEAD~3", "side")


@special("replace/in-linked-worktree", changes=True)
def _(repo):
    replace_commit(repo)
    repo.git("worktree", "add", "-q", "--detach", repo.beside("linked"))
    return {"cwd": repo.beside("linked")}


@special("replace/not-wanted-by-variable")
def _(repo):
    replace_commit(repo)
    return {"env": {"GIT_NO_REPLACE_OBJECTS": "1"}}


@special("replace/not-wanted-by-setting")
def _(repo):
    replace_commit(repo)
    repo.config("[core]\n\tuseReplaceRefs = false")


@special("replace/other-place", changes=True)
def _(repo):
    replace_commit(repo)
    old = repo.git("rev-parse", "HEAD~3")
    repo.git("update-ref", "refs/other/" + old, "refs/replace/" + old)
    repo.git("update-ref", "-d", "refs/replace/" + old)
    return {"env": {"GIT_REPLACE_REF_BASE": "refs/other/"}}


@special("grafts/file", changes=True)
def _(repo):
    write(repo.file(".git/info/grafts"), f"{repo.git('rev-parse', 'HEAD~3')} {repo.git('rev-parse', 'HEAD~9')}\n")


@special("grafts/file-with-commit-graph", changes=True)
def _(repo):
    repo.graph()
    write(repo.file(".git/info/grafts"), f"# comment\n\n{repo.git('rev-parse', 'HEAD~2')}\n")


@special("grafts/GIT_GRAFT_FILE", changes=True)
def _(repo):
    write(repo.beside("grafts"), repo.git("rev-parse", "HEAD~2") + "\n")
    return {"env": {"GIT_GRAFT_FILE": repo.beside("grafts")}}


@special("grafts/empty-file")
def _(repo):
    write(repo.file(".git/info/grafts"), "")


@special("grafts/broken-file")
def _(repo):
    write(repo.file(".git/info/grafts"), "garbage\n")


@special("shallow/clone", changes=True)
def _(repo):
    repo.git("clone", "-q", "--depth=3", "file://" + repo.path, repo.beside("clone"))
    return {"cwd": repo.beside("clone")}


@special("shallow/clone-deepened", changes=True)
def _(repo):
    repo.git("clone", "-q", "--depth=3", "file://" + repo.path, repo.beside("clone"))
    repo.git("fetch", "-q", "--deepen=2", cwd=repo.beside("clone"))
    return {"cwd": repo.beside("clone")}


@special("shallow/linked-worktree-of-clone", changes=True)
def _(repo):
    repo.git("clone", "-q", "--depth=3", "file://" + repo.path, repo.beside("clone"))
    repo.git("worktree", "add", "-q", "--detach", repo.beside("linked"), cwd=repo.beside("clone"))
    return {"cwd": repo.beside("linked")}


@special("shallow/file-in-complete-repository", changes=True)
def _(repo):
    repo.graph()
    write(repo.file(".git/shallow"), repo.git("rev-parse", "HEAD~2") + "\n")


@special("shallow/empty-file")
def _(repo):
    write(repo.file(".git/shallow"), "")


@special("shallow/broken-file")
def _(repo):
    write(repo.file(".git/shallow"), "garbage\n")


@special("shallow/GIT_SHALLOW_FILE", changes=True)
def _(repo):
    write(repo.beside("shallow"), repo.git("rev-parse", "HEAD~2") + "\n")
    return {"env": {"GIT_SHALLOW_FILE": repo.beside("shallow")}}


def partial_clone(repo, what):
    repo.config("[uploadpack]\n\tallowFilter = true\n\tallowAnySHA1InWant = true")
    repo.git("clone", "-q", "--no-checkout", "--filter=" + what, "file://" + repo.path, repo.beside("clone"))
    return repo.beside("clone")


@special("partial/without-blobs")
def _(repo):
    return {"cwd": partial_clone(repo, "blob:none")}


@special("partial/without-trees")
def _(repo):
    return {"cwd": partial_clone(repo, "tree:0")}


@special("partial/without-trees-with-commit-graph")
def _(repo):
    clone = partial_clone(repo, "tree:0")
    repo.git("commit-graph", "write", "--reachable", cwd=clone)
    return {"cwd": clone}


def lose_commits_of_partial_clone(repo, clone):
    """Leaves one commit; git fetches the others when it needs them."""
    packs = os.path.join(clone, ".git/objects/pack")
    shutil.rmtree(packs)
    os.mkdir(packs)
    name = repo.git("pack-objects", os.path.join(packs, "pack"), stdin=(repo.git("rev-parse", "HEAD") + "\n").encode())
    write(os.path.join(packs, f"pack-{name}.promisor"), "")


@special("partial/missing-commits")
def _(repo):
    clone = partial_clone(repo, "tree:0")
    lose_commits_of_partial_clone(repo, clone)
    return {"cwd": clone, "reader_first": True}


@special("partial/missing-commits-without-fetching")
def _(repo):
    clone = partial_clone(repo, "tree:0")
    lose_commits_of_partial_clone(repo, clone)
    return {"cwd": clone, "env": {"GIT_NO_LAZY_FETCH": "1"}}


@special("format/sha256")
def _(repo):
    other = repo.beside("other")
    repo.git("init", "-q", "--object-format=sha256", other)
    for number in range(5):
        repo.git("commit", "-q", "--allow-empty", "-m", f"commit {number}", cwd=other)
    return {"cwd": other}


@special("format/sha256-with-commit-graph")
def _(repo):
    other = repo.beside("other")
    repo.git("init", "-q", "--object-format=sha256", other)
    for number in range(5):
        repo.git("commit", "-q", "--allow-empty", "-m", f"commit {number}", cwd=other)
    repo.git("commit-graph", "write", "--reachable", cwd=other)
    return {"cwd": other}


for name, text in {"version-1": "[core]\n\trepositoryformatversion = 1", "version-99": "[core]\n\trepositoryformatversion = 99", "version-1-unknown-extension": "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tsomething = true",
                   "version-0-unknown-extension": "[extensions]\n\tsomething = true", "version-1-noop": "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tnoop = true", "version-0-partial-clone": "[extensions]\n\tpartialClone = origin",
                   "unknown-hash": "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tobjectFormat = md5", "wrong-hash": "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tobjectFormat = sha256",
                   "sha1-extension": "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tobjectFormat = sha1", "unknown-refs": "[core]\n\trepositoryformatversion = 1\n[extensions]\n\trefStorage = something",
                   "wrong-refs": "[core]\n\trepositoryformatversion = 1\n[extensions]\n\trefStorage = reftable", "version-not-a-number": "[core]\n\trepositoryformatversion = x", "relative-worktrees": "[core]\n\trepositoryformatversion = 1\n[extensions]\n\trelativeWorktrees = true"}.items():
    @special("format/" + name)
    def _(repo, text=text):
        repo.config(text)


@special("format/worktree-config", changes=True)
def _(repo):
    repo.git("config", "extensions.worktreeConfig", "true")
    write(repo.beside("mailmap"), OTHER_MAILMAP)
    repo.git("config", "--worktree", "mailmap.file", repo.beside("mailmap"))


@special("format/worktree-config-of-linked", changes=True)
def _(repo):
    repo.git("config", "extensions.worktreeConfig", "true")
    repo.git("worktree", "add", "-q", "--detach", repo.beside("linked"))
    write(repo.beside("mailmap"), OTHER_MAILMAP)
    repo.git("config", "--worktree", "mailmap.file", repo.beside("mailmap"), cwd=repo.beside("linked"))
    return {"cwd": repo.beside("linked")}


@special("format/bare", changes=True)
def _(repo):
    repo.git("clone", "-q", "--bare", repo.path, repo.beside("bare"))
    return {"cwd": repo.beside("bare")}


@special("format/bare-with-mailmap", changes=True)
def _(repo):
    repo.write(".mailmap", OTHER_MAILMAP)
    repo.git("add", ".mailmap")
    repo.git("commit", "-q", "-m", "mailmap")
    repo.git("clone", "-q", "--bare", repo.path, repo.beside("bare"))
    return {"cwd": repo.beside("bare")}


@special("format/bare-setting-with-work-tree", changes=True)
def _(repo):
    repo.config("[core]\n\tbare = true")


@special("format/bare-not-allowed")
def _(repo):
    repo.git("clone", "-q", "--bare", repo.path, repo.beside("bare"))
    return {"cwd": repo.beside("bare"), "env": repo.home(".gitconfig", "[safe]\n\tbareRepository = explicit\n")}


# Settings

for text in ("log.showSignature=true", "log.showSignature", "log.showSignature=maybe", "log.mailmap=false", "log.mailmap=true", "log.date=iso", "log.date=nonsense", "log.decorate=full", "log.decorate=nonsense",
             "log.showRoot=false", "log.follow=true", "log.abbrevCommit=true", "log.excludeDecoration=refs/tags/*", "log.initialDecorationSet=all", "log.graphColors=red", "log.diffMerges=first-parent", "log.diffMerges=nonsense",
             "format.pretty=oneline", "format.pretty=nonsense", "format.notes=other", "format.encodeEmailHeaders=false", "i18n.logOutputEncoding=ISO-8859-1", "i18n.logOutputEncoding=nonsense", "i18n.commitEncoding=ISO-8859-1",
             "i18n.commitEncoding", "core.commitGraph=false", "core.commitGraph=nonsense", "commitGraph.readChangedPaths=false", "commitGraph.generationVersion=1", "commitGraph.changedPathsVersion=0", "core.abbrev=5", "core.abbrev=nonsense",
             "core.warnAmbiguousRefs=false", "core.quotePath=false", "core.pager=cat", "core.fileMode=nonsense", "core.compression=99", "core.packedGitWindowSize=4096", "core.packedGitLimit=4096", "core.deltaBaseCacheLimit=1",
             "core.bigFileThreshold=10", "core.multiPackIndex=false", "core.logAllRefUpdates=nonsense", "core.attributesFile", "core.whitespace=nonsense", "core.checkStat=nonsense", "core.precomposeUnicode=true", "core.preferSymlinkRefs=true",
             "color.ui=always", "color.ui=nonsense", "color.diff=always", "color.diff.commit=red", "color.diff.commit=nonsense", "color.decorate.head=blue", "diff.renames=nonsense", "diff.algorithm=nonsense", "diff.context=-1", "diff.noprefix=true",
             "diff.orderFile=/no/such/file", "diff.wsErrorHighlight=nonsense", "diff.colorMoved=nonsense", "diff.ignoreSubmodules=nonsense", "diff.mnemonicPrefix=true", "diff.external=false", "pretty.x=format:%H", "gpg.format=nonsense", "gpg.program", "gpg.minTrustLevel=nonsense",
             "grep.patternType=nonsense", "alias.log=log --oneline", "pager.log=false", "mailmap.blob=HEAD:.mailmap", "mailmap.blob=HEAD:no-such-file", "mailmap.blob=HEAD", "mailmap.file", "mailmap.file=", "mailmap.file=/no/such/file", "mailmap.file=/",
             "submodule.recurse=true", "index.version=99", "extensions.worktreeConfig=true", "trace2.normalTarget=0", "feature.manyFiles=true", "feature.experimental=true", "advice.graftFileDeprecated=false", "user.useConfigOnly=true", "nonsense.key=value"):
    @special(f"setting/{text}".replace("/", "|").replace("setting|", "setting/", 1))
    def _(repo, text=text):
        key, separator, value = text.partition("=")
        section, _, name = key.rpartition(".")
        section, _, subsection = section.partition(".")
        subsection = f' "{subsection}"' if subsection else ""
        repo.config(f"[{section}{subsection}]\n\t{name}{' = ' + value if separator else ''}")


@special("setting/typical", served=True)
def _(repo):
    environment = repo.home(".gitconfig", "[user]\n\tname = Some One\n\temail = one@example.net\n\tsigningKey = 1234\n[core]\n\teditor = vim\n\tpager = less\n\texcludesFile = ~/.gitignore\n\tautocrlf = input\n[init]\n\tdefaultBranch = main\n"
                            "[pull]\n\trebase = true\n[alias]\n\tlg = log --graph\n\tst = status\n[color]\n\tui = auto\n[push]\n\tdefault = simple\n[commit]\n\tgpgSign = true\n[merge]\n\tconflictStyle = diff3\n[credential]\n\thelper = store\n"
                            "[diff]\n\tcolorMoved = default\n\talgorithm = histogram\n[rerere]\n\tenabled = true\n[fetch]\n\tprune = true\n")
    repo.config('[remote "origin"]\n\turl = https://example.net/x.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n[branch "main"]\n\tremote = origin\n\tmerge = refs/heads/main')
    repo.git("update-ref", "refs/remotes/origin/main", "HEAD~2")
    return {"env": environment}


@special("setting/syntax-error")
def _(repo):
    repo.config("[core\nx")


@special("setting/syntax-error-in-home")
def _(repo):
    return {"env": repo.home(".gitconfig", "garbage\n")}


@special("setting/file-without-access")
def _(repo):
    environment = repo.home(".gitconfig", "[core]\n")
    os.chmod(os.path.join(environment["HOME"], ".gitconfig"), 0)
    return {"env": environment}


@special("mailmap/setting-in-repository", served=True, changes=True)
def _(repo):
    repo.write("other mailmap", OTHER_MAILMAP)
    repo.config(f"[mailmap]\n\tfile = {repo.file('other mailmap')}")


@special("mailmap/setting-in-home", served=True, changes=True)
def _(repo):
    environment = repo.home(".gitconfig", "[mailmap]\n\tfile = ~/my-mailmap\n")
    write(os.path.join(environment["HOME"], "my-mailmap"), OTHER_MAILMAP)
    return {"env": environment}


@special("mailmap/setting-in-linked-worktree", served=True, changes=True)
def _(repo):
    repo.write("other-mailmap", OTHER_MAILMAP)
    repo.config(f"[mailmap]\n\tfile = {repo.file('other-mailmap')}")
    repo.git("worktree", "add", "-q", "--detach", repo.beside("linked"))
    return {"cwd": repo.beside("linked")}


@special("mailmap/setting-relative-to-top", served=True, changes=True)
def _(repo):
    repo.write("other-mailmap", OTHER_MAILMAP)
    repo.write("deep/other-mailmap", "Wrong <wrong@example.org> <a0@example.net>\n")
    repo.config("[mailmap]\n\tfile = other-mailmap")
    return {"cwd": repo.file("deep")}


@special("mailmap/both-with-the-same-email", served=True, changes=True)
def _(repo):
    repo.write("other-mailmap", "From File <file@example.org> <a1@example.net>\n")
    repo.config(f"[mailmap]\n\tfile = {repo.file('other-mailmap')}")


@special("mailmap/both-and-blob", changes=True)
def _(repo):
    blob = repo.git("hash-object", "-w", "--stdin", stdin=b"From Blob <blob@example.org> <a1@example.net>\n<blob@example.org> <a2@example.net>\n")
    repo.write("other-mailmap", "From File <a2@example.net>\n")
    repo.config(f"[mailmap]\n\tfile = {repo.file('other-mailmap')}\n\tblob = {blob}")


for name, value in {"in-quotes": '"{0}"', "partly-in-quotes": '{1}"other"-mailmap', "with-comment": "{0} # comment", "with-semicolon": "{0};comment", "with-escape": '"{1}other\\u0020"', "continued": "{1}other\\\n-mailmap", "with-spaces": "   {0}   ",
                    "in-capitals": "{0}"}.items():
    @special(f"mailmap/setting-{name}")
    def _(repo, value=value, name=name):
        path = repo.write("other-mailmap", OTHER_MAILMAP)
        section = "[MailMap]\n\tFILE" if name == "in-capitals" else "[mailmap] file"
        repo.config(f"{section} = {value.format(path, repo.path + '/')}")


@special("mailmap/last-setting-wins", changes=True)
def _(repo):
    repo.write("other-mailmap", OTHER_MAILMAP)
    repo.config(f"[mailmap]\n\tfile = /no/such/file\n\tfile = {repo.file('other-mailmap')}")


@special("mailmap/setting-is-optional")
def _(repo):
    repo.config("[mailmap]\n\tfile = :(optional)/no/such/file")


@special("mailmap/link", changes=True)
def _(repo):
    repo.write("target", OTHER_MAILMAP)
    os.unlink(repo.file(".mailmap"))
    os.symlink("target", repo.file(".mailmap"))


@special("mailmap/setting-is-a-link", changes=True)
def _(repo):
    repo.write("target", OTHER_MAILMAP)
    os.symlink("target", repo.file("link"))
    repo.config("[mailmap]\n\tfile = link")


@special("mailmap/directory", changes=True)
def _(repo):
    os.unlink(repo.file(".mailmap"))
    os.mkdir(repo.file(".mailmap"))


@special("mailmap/without-access", changes=True)
def _(repo):
    os.chmod(repo.file(".mailmap"), 0)


@special("mailmap/only-committed", changes=True)
def _(repo):
    repo.git("add", ".mailmap")
    repo.git("commit", "-q", "-m", "mailmap")
    os.unlink(repo.file(".mailmap"))


INCLUDES = {
    "path": ("[include]\n\tpath = {file}", True), "relative": ("[include]\n\tpath = ../included", True), "home": ("[include]\n\tpath = ~/included", False), "gitdir": ('[includeIf "gitdir:{git_dir}"]\n\tpath = {file}', True),
    "gitdir-slash": ('[includeIf "gitdir:{parent}/"]\n\tpath = {file}', True), "gitdir-pattern": ('[includeIf "gitdir:**/repo/.git"]\n\tpath = {file}', True), "gitdir-ignoring-case": ('[includeIf "gitdir/i:**/REPO/**"]\n\tpath = {file}', True),
    "gitdir-other": ('[includeIf "gitdir:/other/"]\n\tpath = {file}', False), "branch": ('[includeIf "onbranch:main"]\n\tpath = {file}', True), "branch-pattern": ('[includeIf "onbranch:m*"]\n\tpath = {file}', True),
    "other-branch": ('[includeIf "onbranch:side"]\n\tpath = {file}', False), "url": ('[remote "o"]\n\turl = https://example.net/x\n[includeIf "hasconfig:remote.*.url:https://example.net/**"]\n\tpath = {file}', True),
    "unknown-condition": ('[includeIf "something:x"]\n\tpath = {file}', False), "missing": ("[include]\n\tpath = /no/such/file", False), "itself": ("[include]\n\tpath = {git_dir}/config", False),
}
for name, (text, works) in INCLUDES.items():
    @special("include/" + name, changes=works, since=(2, 36) if name == "url" else (0, 0))
    def _(repo, text=text):
        repo.write("other-mailmap", OTHER_MAILMAP)
        included = repo.write("included", f"[mailmap]\n\tfile = {repo.file('other-mailmap')}\n")
        repo.config(text.format(file=included, git_dir=repo.git_dir, parent=os.path.dirname(repo.path)))


# Variables

def other_mailmap(repo):
    return repo.write("other-mailmap", OTHER_MAILMAP)


@special("variable/GIT_CONFIG_COUNT", changes=True)
def _(repo):
    return {"env": {"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "mailmap.file", "GIT_CONFIG_VALUE_0": other_mailmap(repo)}}


@special("variable/GIT_CONFIG_COUNT-broken")
def _(repo):
    return {"env": {"GIT_CONFIG_COUNT": "1"}}


@special("variable/GIT_CONFIG_PARAMETERS", changes=True)
def _(repo):
    return {"env": {"GIT_CONFIG_PARAMETERS": f"'mailmap.file={other_mailmap(repo)}'"}}


@special("variable/GIT_CONFIG_PARAMETERS-new-form", changes=True)
def _(repo):
    return {"env": {"GIT_CONFIG_PARAMETERS": f"'mailmap.file'='{other_mailmap(repo)}'"}}


@special("variable/GIT_CONFIG_GLOBAL", changes=True)
def _(repo):
    return {"env": {"GIT_CONFIG_GLOBAL": repo.write("settings", f"[mailmap]\n\tfile = {other_mailmap(repo)}\n")}}


@special("variable/GIT_CONFIG_SYSTEM", changes=True)
def _(repo):
    return {"env": {"GIT_CONFIG_SYSTEM": repo.write("settings", f"[mailmap]\n\tfile = {other_mailmap(repo)}\n"), "GIT_CONFIG_NOSYSTEM": None}}


@special("variable/XDG_CONFIG_HOME", changes=True)
def _(repo):
    repo.write("xdg/git/config", f"[mailmap]\n\tfile = {other_mailmap(repo)}\n")
    return {"env": {"XDG_CONFIG_HOME": repo.file("xdg")}}


@special("variable/xdg-in-home", changes=True)
def _(repo):
    return {"env": repo.home(".config/git/config", f"[mailmap]\n\tfile = {other_mailmap(repo)}\n")}


@special("variable/no-HOME")
def _(repo):
    return {"env": {"HOME": None}}


@special("variable/GIT_DIR", changes=True)
def _(repo):
    os.mkdir(repo.beside("empty"))
    return {"cwd": repo.beside("empty"), "env": {"GIT_DIR": repo.git_dir}}


@special("variable/GIT_DIR-relative")
def _(repo):
    return {"env": {"GIT_DIR": ".git"}}


@special("variable/GIT_DIR-broken")
def _(repo):
    return {"env": {"GIT_DIR": "/no/such/directory"}}


@special("variable/GIT_WORK_TREE", changes=True)
def _(repo):
    os.makedirs(os.path.join(repo.beside("tree"), "deep"))
    write(os.path.join(repo.beside("tree"), ".mailmap"), OTHER_MAILMAP)
    return {"cwd": os.path.join(repo.beside("tree"), "deep"), "env": {"GIT_DIR": repo.git_dir, "GIT_WORK_TREE": repo.beside("tree")}}


@special("variable/GIT_WORK_TREE-from-outside")
def _(repo):
    os.mkdir(repo.beside("tree"))
    write(os.path.join(repo.beside("tree"), ".mailmap"), OTHER_MAILMAP)
    return {"env": {"GIT_DIR": repo.git_dir, "GIT_WORK_TREE": repo.beside("tree")}}


@special("variable/GIT_COMMON_DIR", changes=True)
def _(repo):
    os.mkdir(repo.beside("private"))
    write(os.path.join(repo.beside("private"), "HEAD"), "ref: refs/heads/side\n")
    return {"env": {"GIT_DIR": repo.beside("private"), "GIT_COMMON_DIR": repo.git_dir, "GIT_WORK_TREE": repo.path}}


@special("variable/GIT_OBJECT_DIRECTORY")
def _(repo):
    shutil.move(repo.file(".git/objects"), repo.beside("elsewhere"))
    os.mkdir(repo.file(".git/objects"))
    return {"env": {"GIT_OBJECT_DIRECTORY": repo.beside("elsewhere")}}


@special("variable/GIT_NAMESPACE")
def _(repo):
    return {"env": {"GIT_NAMESPACE": "space"}}


@special("variable/GIT_CEILING_DIRECTORIES")
def _(repo):
    os.mkdir(repo.file("deep"))
    return {"cwd": repo.file("deep"), "env": {"GIT_CEILING_DIRECTORIES": repo.path}}


@special("variable/GIT_DISCOVERY_ACROSS_FILESYSTEM", served=True)
def _(repo):
    return {"env": {"GIT_DISCOVERY_ACROSS_FILESYSTEM": "1"}}


@special("variable/GIT_ICASE_PATHSPECS")
def _(repo):
    return {"env": {"GIT_ICASE_PATHSPECS": "1", "GIT_LITERAL_PATHSPECS": "1"}}


for name, value in {"GIT_TRACE": "1", "GIT_TRACE2": "1", "GIT_PAGER": "cat", "GIT_PAGER_IN_USE": "1", "GIT_FLUSH": "1", "GIT_REF_PARANOIA": "1", "GIT_COMMIT_GRAPH_PARANOIA": "1", "GIT_PROTOCOL": "version=2", "GIT_DEFAULT_HASH": "sha256", "GIT_DEFAULT_REF_FORMAT": "reftable",
                    "GIT_ALLOW_PROTOCOL": "", "GIT_INDEX_FILE": "/no/such/file", "GIT_CONFIG": "/no/such/file", "GIT_ATTR_SOURCE": "HEAD", "GIT_OPTIONAL_LOCKS": "0", "GIT_PREFIX": "x/", "GIT_REFLOG_ACTION": "x", "GIT_EXTERNAL_DIFF": "false", "GIT_DIFF_OPTS": "-u1",
                    "GIT_IMPLICIT_WORK_TREE": "0", "GIT_INTERNAL_SUPER_PREFIX": "x/", "GIT_ADVICE": "0"}.items():
    @special(f"variable/{name}")
    def _(repo, name=name, value=value):
        repo.graph()
        return {"env": {name: value}}


for name, value in {"C": "C", "POSIX": "POSIX", "none": None, "latin-1": "de_DE.ISO-8859-1", "nonsense": "nonsense"}.items():
    @special(f"variable/locale-{name}", served=name in ("C", "POSIX", "none"), changes=True)
    def _(repo, value=value):
        repo.write(".mailmap", "René <rené@example.org> <A1@example.net>\n")
        repo.git("-c", "i18n.commitEncoding=ISO-8859-1", "commit", "-q", "--allow-empty", "-m", "x", env={"GIT_AUTHOR_NAME": "Zo\udceb"})
        return {"env": {"LANG": value, "LC_ALL": value}}


@special("variable/TZ", served=True)
def _(repo):
    return {"env": {"TZ": "America/New_York"}}


@special("owner/different", changes=True, since=(2, 36))
def _(repo):
    # The variable is git's own way to test this without another user.
    return {"env": {"GIT_TEST_ASSUME_DIFFERENT_OWNER": "1"}}


@special("owner/different-but-trusted")
def _(repo):
    return {"env": {"GIT_TEST_ASSUME_DIFFERENT_OWNER": "1", **repo.home(".gitconfig", f"[safe]\n\tdirectory = {repo.path}\n")}}


# Damage

def broken_file(path, source):
    """Change one byte, or cut the file off."""
    content = bytearray(read(path))
    position = source.randrange(len(content))
    if source.random() < 0.2:
        del content[position:]
    else:
        content[position] ^= source.choice([1, 0x80, 0xff, 0x10])
    overwrite(path, bytes(content))


def broken_part(path, source, chunks, inside):
    """Change one byte inside or outside of the given chunks of a commit-graph."""
    content = bytearray(read(path))
    count = content[6]
    table = [(bytes(content[8 + 12 * n:12 + 12 * n]), int.from_bytes(content[12 + 12 * n:20 + 12 * n], "big")) for n in range(count + 1)]
    areas = [range(start, table[number + 1][1]) for number, (name, start) in enumerate(table[:-1]) if name in chunks]
    parents_and_dates = next(start for name, start in table if name == b"CDAT")
    end = min(start for _, start in table if start > parents_and_dates)
    size_of_parents = 28
    positions = [position for area in areas for position in area]
    dates = [position for position in range(parents_and_dates, end) if (position - parents_and_dates) % 36 >= size_of_parents]
    positions = sorted(set(positions) | set(dates))
    if not inside:
        positions = sorted(set(range(len(content))) - set(positions))
    content[source.choice(positions)] ^= source.choice([1, 0x80, 0xff, 0x10])
    overwrite(path, bytes(content))


LOOSE_DAMAGE = {
    "empty": lambda data: b"", "truncated": lambda data: data[:len(data) // 2], "one-byte-missing": lambda data: data[:-1], "text-behind": lambda data: data + b"text", "garbage": lambda data: b"garbage",
    "changed-in-the-middle": lambda data: data[:40] + bytes([data[40] ^ 0xff]) + data[41:], "changed-checksum": lambda data: data[:-1] + bytes([data[-1] ^ 1]),
}


def rewrite_loose(repo, revision, change):
    path = repo.object_file(revision)
    overwrite(path, zlib.compress(change(zlib.decompress(read(path)))))


CONTENT_DAMAGE = {
    "wrong-content": lambda data: data.replace(b"commit ", b"COMMIT ", 2).replace(b"COMMIT ", b"commit ", 1), "wrong-type": lambda data: data.replace(b"commit", b"blob", 1), "unknown-type": lambda data: data.replace(b"commit", b"thing", 1),
    "size-too-small": lambda data: b"commit 100\0" + data.partition(b"\0")[2], "size-too-large": lambda data: b"commit 9999\0" + data.partition(b"\0")[2], "size-with-leading-zero": lambda data: data.replace(b"commit ", b"commit 0", 1),
    "no-size": lambda data: b"commit \0" + data.partition(b"\0")[2], "no-header": lambda data: data.partition(b"\0")[2], "size-too-large-for-memory": lambda data: b"commit 9999999999999999\0" + data.partition(b"\0")[2], "overflowing-size": lambda data: b"commit " + b"9" * 40 + b"\0" + data.partition(b"\0")[2],
}

for graph in (False, True):
    for where in ("HEAD", "HEAD~7"):
        suffix = f"{where}{'-with-graph' if graph else ''}"
        for name, change in LOOSE_DAMAGE.items():
            @special(f"damage/loose-{name}-{suffix}")
            def _(repo, change=change, graph=graph, where=where):
                repo.loosened()
                if graph:
                    repo.graph()
                path = repo.object_file(where)
                overwrite(path, change(read(path)))
        for name, change in CONTENT_DAMAGE.items():
            @special(f"damage/loose-{name}-{suffix}")
            def _(repo, change=change, graph=graph, where=where):
                repo.loosened()
                if graph:
                    repo.graph()
                rewrite_loose(repo, where, change)

        @special(f"damage/loose-missing-{suffix}")
        def _(repo, graph=graph, where=where):
            repo.loosened()
            if graph:
                repo.graph()
            os.unlink(repo.object_file(where))

        @special(f"damage/loose-but-also-packed-{suffix}")
        def _(repo, graph=graph, where=where):
            repo.git("repack", "-aq")
            if graph:
                repo.graph()
            path = repo.object_file(where)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            if os.path.exists(path):
                os.chmod(path, 0o644)
            write(path, b"garbage")


@special("damage/pack-but-also-loose")
def _(repo):
    repo.loosened().git("repack", "-aq")
    path = repo.only_pack()
    data = read(path)
    overwrite(path, data[:100] + bytes(len(data) - 120) + data[-20:])


@special("damage/pack-without-index")
def _(repo):
    os.unlink(repo.packed().only_pack(".idx"))


@special("damage/index-without-pack")
def _(repo):
    os.unlink(repo.packed().only_pack())


@special("damage/deep-in-a-long-history")
def _(repo):
    """The reader has printed a lot when it finds out."""
    return long_history_with_damage(repo, graph=True)


@special("damage/deep-in-a-long-history-without-graph")
def _(repo):
    return long_history_with_damage(repo, graph=False)


def long_history_with_damage(repo, graph):
    git_dir = init(repo.beside("long"))
    contents, parents = [], []
    for number in range(5000):
        contents.append(commit(parents, message=f"commit {number}\n\n{'text ' * 20}\n"))
        parents = [object_id("commit", contents[-1])]
    write_pack(repo.suite, repo.beside("long"), contents[:1000] + contents[1001:])
    path = loose_path(git_dir, write_loose(git_dir, contents[1000]))
    set_head(git_dir, parents[0], "main")
    if graph:
        repo.git("commit-graph", "write", "--reachable", cwd=repo.beside("long"))
    os.unlink(path)
    return {"cwd": repo.beside("long")}


def random_damage(suite):
    def compare(kind, seed):
        repo = prepared(suite)
        source = random.Random(f"{kind} {seed}")
        if kind == "loose":
            repo.loosened()
            broken_file(repo.object_file(f"HEAD~{source.randrange(20)}"), source)
        elif kind in ("pack", "index", "multi-pack-index", "packed-refs"):
            repo.packed()
            if source.random() < 0.5:
                repo.graph()
            if kind == "multi-pack-index":
                repo.git("multi-pack-index", "write")
            path = {"pack": lambda: repo.only_pack(), "index": lambda: repo.only_pack(".idx"), "packed-refs": lambda: repo.file(".git/packed-refs"),
                    "multi-pack-index": lambda: repo.file(".git/objects/pack/multi-pack-index")}[kind]()
            broken_file(path, source)
        elif kind == "commit-graph-truncated":
            path = repo.graph()
            content = read(path)
            overwrite(path, content[:source.randrange(len(content))])
        else:
            broken_part(repo.graph(), source, (b"GDA2", b"GDO2", b"GDAT", b"GDOV"), inside=kind == "commit-graph-dates-and-generations")
        suite.compare(repo.path, must_serve=False, unchanged=repo.path)

    for kind in ("loose", "pack", "index", "multi-pack-index", "packed-refs", "commit-graph", "commit-graph-truncated", "commit-graph-dates-and-generations"):
        for seed in range(400 if suite.full else 25):
            yield Case(f"special/random-damage/{kind}/{seed}", lambda kind=kind, seed=seed: compare(kind, seed))


NO_COMMIT_GRAPH = ("negative", "very-negative", "2^64-2", "2^64-1", "2^64", "30-digits", "300-digits")


def commit_graphs_with_odd_dates(suite):
    """Git stores 34 bits of the date and handles larger ones apart, or never finishes."""
    def compare(name, split):
        directory = suite.scratch()
        git_dir = init(directory)
        old = write_loose(git_dir, commit(message="old\n"))
        side = write_loose(git_dir, commit([old], message="side\n"))
        odd = write_loose(git_dir, commit([old], committer=b"C <c@example.net>" + DATES[name], message="odd\n"))
        merge = write_loose(git_dir, commit([side, odd], message="merge\n"))
        set_head(git_dir, merge, "main")
        for wanted in ([odd, merge] if split else [merge]):
            result = suite.git(["commit-graph", "write", "--stdin-commits", *(["--split=no-merge"] if split else [])], directory,
                               stdin=wanted.encode() + b"\n", check=False, timeout=5)
            if result.status != 0:
                raise Skipped(f"git {suite.version} cannot write a commit-graph with the date {name} ({result.status})")
        suite.compare(directory, unchanged=directory)
    for name in DATES:
        if name not in NO_COMMIT_GRAPH and not name.startswith("timezone"):
            for split in (False, True):
                yield Case(f"special/commit-graph-with-date/{name}{'-split' if split else ''}", lambda name=name, split=split: compare(name, split))


def prepared(suite):
    return Repository(suite, suite.fresh_copy_of("small", small_history(suite)))


def compare_special(suite, prepare, served, changes, since):
    if not suite.git_at_least(*since):
        raise Skipped(f"git {suite.version} does not know this")
    repo = prepared(suite)
    try:
        before = suite.git(["log", *MAIN_VIEW], repo.path).stdout
        options = prepare(repo) or {}
        unchanged = None if options.get("reader_first") else os.path.dirname(repo.path)
        expected, _ = suite.compare(options.pop("cwd", repo.path), options.pop("args", MAIN_VIEW), must_serve=served, unchanged=unchanged, **options)
        if changes and expected.stdout == before:
            raise RuntimeError("git prints the same as without what this case is about")
    finally:
        if not suite.keep:
            shutil.rmtree(os.path.dirname(repo.path), ignore_errors=True)


def cases(suite):
    for name, prepare, served, changes, since in SPECIAL:
        yield Case("special/" + name, lambda prepare=prepare, served=served, changes=changes, since=since: compare_special(suite, prepare, served, changes, since))
    yield from random_damage(suite)
    yield from commit_graphs_with_odd_dates(suite)
