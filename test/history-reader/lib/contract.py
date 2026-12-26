"""Layer 1: the bytes and the exit status of the reader for all kinds of commits."""

import os
import random
import re
import signal
import subprocess

from harness import DONE, FAILED, FORMAT, MAIN_VIEW, MAIN_VIEW_HEAD, OPTIONS, Failure, wait_until_gone
from objects import commit, init, object_id, set_head, write, write_loose, write_pack
from odd_commits import BASE, odd_commits, prints_undefined
from runner import Case

PARENTS = [object_id("commit", content) for content in BASE]

# What git prints for these is not a complete history, so that the reader must not either.
GIT_FAILS = re.compile(r"structure/(no-tree|empty|short-tree|tree-not|long-tree|tree-with-car|only-tree|random|parent-missing|second-parent|"
                       r"null-parent|short-parent|abbrev|parent-not-hex|parent-with-|parent-is-the-tree|nothing-after-tree)")
ENDS_THE_HISTORY = re.compile(r"structure/parent-at-end")


def build_odd(suite, packed, encoded):
    def build(directory):
        git_dir = init(directory)
        contents = BASE + list(encoded.values())
        if packed:
            write_pack(suite, directory, contents)
        else:
            for content in contents:
                write_loose(git_dir, content)
        set_head(git_dir, PARENTS[0], "main")
    return build


def each_odd_commit(suite):
    commits = odd_commits(PARENTS)
    for storage in ("loose", "packed") if suite.full else ("loose",):
        build = build_odd(suite, storage == "packed", commits)

        def compare(content, storage=storage, build=build):
            directory = suite.copy_of("odd " + storage, build)
            set_head(os.path.join(directory, ".git"), object_id("commit", content))
            suite.compare(directory, undefined=object_id("commit", content) if prints_undefined(content) else None)
        for name, content in commits.items():
            yield Case(f"contract/{storage}/{name}", lambda content=content, compare=compare: compare(content))


def odd_commits_in_a_row(suite):
    """One commit must not influence what is printed for the next."""
    def compare(packed, seed):
        directory = suite.scratch()
        git_dir = init(directory)
        contents, parents = list(BASE), PARENTS
        odd = [(name, content) for name, content in odd_commits(PARENTS).items() if not GIT_FAILS.search(name) and not ENDS_THE_HISTORY.search(name)
               and not prints_undefined(content) and len(content) < 100000]
        random.Random(seed).shuffle(odd)
        first = b"parent " + PARENTS[0].encode() + b"\n"
        for _, content in odd:
            content = content.replace(first, b"parent " + parents[0].encode() + b"\n", 1)
            contents.append(content)
            if first.replace(PARENTS[0].encode(), parents[0].encode()) in content.partition(b"author")[0]:
                parents = [object_id("commit", content)]
        if packed:
            write_pack(suite, directory, contents)
        else:
            for content in contents:
                write_loose(git_dir, content)
        set_head(git_dir, parents[0], "main")
        expected, _ = suite.compare(directory, unchanged=directory)
        if expected.stdout.count(b"\x03\ncommit") < len(odd) * 0.9:
            raise RuntimeError("the history has lost commits")
    for number in range(20 if suite.full else 4):
        yield Case(f"contract/in-a-row/{number}", lambda number=number: compare(number % 2, number))


NAMES = [b"Joe", b"JOE", b"joe", b"Joe R. Developer", b"Joe ", b"", "José".encode(), "JOSÉ".encode(), b"Jos\xe9", b"Joe\tR", b"Jo", b"Joey", b"#Joe", b"[Joe]", b"Joe_", b"Joe^"]
EMAILS = [b"joe@example.net", b"JOE@Example.NET", b"joe@example", b"joe@example.net.org", b"", b" joe@example.net", b"joe@example.net ", b"bob@example.net", b"joe",
          b"bugs@example.net", "josé@example.net".encode(), "JOSÉ@example.net".encode(), b"[joe]@example.net", b"_joe@example.net", b"^joe@example.net"]

MAILMAPS = {
    "none": None, "empty": b"", "only-newline": b"\n", "comment": b"# Proper <joe@example.net>\n",
    "comment-after-space": b" # Proper <joe@example.net>\n", "comment-at-end": b"Proper <joe@example.net> # comment\n",
    "comment-with-email-at-end": b"Proper <joe@example.net> # comment <bob@example.net>\n",
    "name": b"Proper Name <joe@example.net>\n", "email": b"<proper@example.org> <joe@example.net>\n",
    "name-and-email": b"Proper Name <proper@example.org> <joe@example.net>\n",
    "name-and-email-for-name": b"Proper Name <proper@example.org> Joe <joe@example.net>\n",
    "email-for-name": b"<proper@example.org> Joe <joe@example.net>\n",
    "only-an-email": b"<joe@example.net>\n", "email-in-capitals": b"Proper Name <JOE@EXAMPLE.NET>\n",
    "name-in-capitals": b"Proper Name <proper@example.org> JOE <Joe@Example.Net>\n",
    "non-ascii-capitals": "Proper <proper@example.org> JOSÉ <JOSÉ@EXAMPLE.NET>\nOther <josé@example.net>\n".encode(),
    "no-newline-at-end": b"Proper Name <joe@example.net>", "carriage-return": b"Proper Name <joe@example.net>\r\nOther <proper@example.org> <bob@example.net>\r\n",
    "spaces": b"   Proper   Name   <proper@example.org>   Joe   <joe@example.net>   \n", "tabs": b"\tProper\tName\t<proper@example.org>\tJoe\t<joe@example.net>\t\n",
    "spaces-in-email": b"Proper < joe@example.net >\nOther <proper@example.org> <joe@example.net >\n", "no-spaces": b"Proper<proper@example.org>Joe<joe@example.net>\n",
    "vertical-tab": b"\x0bProper\x0b<proper@example.org>\x0bJoe\x0b<joe@example.net>\n",
    "empty-email": b"Proper <>\n", "empty-old-email": b"Proper <proper@example.org> <>\n", "empty-old-email-for-name": b"Proper <proper@example.org> Joe <>\n",
    "empty-new-email": b"Proper <> <joe@example.net>\n", "empty-new-email-for-name": b"<> Joe <joe@example.net>\n",
    "no-closing-bracket": b"Proper <joe@example.net\nOther <bob@example.net>\n", "second-without-closing-bracket": b"Proper <joe@example.net> <bob@example.net\n",
    "no-opening-bracket": b"Proper joe@example.net>\n", "text-after": b"Proper <joe@example.net> text\n", "three-emails": b"Proper <proper@example.org> Joe <joe@example.net> Bob <bob@example.net>\n",
    "double-brackets": b"Proper <<joe@example.net>>\n", "email-with-closing-bracket-first": b"> Proper <joe@example.net>\n",
    "nul": b"Proper\0 <joe@example.net>\nOther <bob@example.net>\n", "nul-after": b"Proper <joe@example.net>\0<bob@example.net>\nOther <bugs@example.net>\n",
    "last-wins": b"First <joe@example.net>\nSecond <joe@example.net>\n", "last-wins-for-name": b"First <proper@example.org> Joe <joe@example.net>\nSecond <other@example.org> joe <JOE@example.net>\n",
    "merged-name-then-email": b"First <joe@example.net>\n<proper@example.org> <joe@example.net>\n", "merged-email-then-name": b"<proper@example.org> <joe@example.net>\nFirst <joe@example.net>\n",
    "name-first-then-general": b"General <general@example.org> <joe@example.net>\nSpecial <special@example.org> Joe <joe@example.net>\n",
    "general-first-then-name": b"Special <special@example.org> Joe <joe@example.net>\nGeneral <general@example.org> <joe@example.net>\n",
    "name-entry-without-new-name": b"General <general@example.org> <joe@example.net>\n<special@example.org> Joe <joe@example.net>\n",
    "name-entry-with-only-name": b"General <general@example.org> <joe@example.net>\nSpecial <joe@example.net> Joe <joe@example.net>\n",
    "only-names-for-email": b"Special <special@example.org> Nobody <joe@example.net>\n", "not-recursive": b"Second <joe@example.net>\nThird <third@example.org> Second <joe@example.net>\n",
    "chain": b"A <bob@example.net> <joe@example.net>\nB <c@example.org> <bob@example.net>\n", "swap": b"<bob@example.net> <joe@example.net>\n<joe@example.net> <bob@example.net>\n",
    "prefixes": b"P <joe@example>\nQ <joe>\nR <joe@example.net.org>\n", "name-prefixes": b"P <p@example.org> Jo <joe@example.net>\nQ <q@example.org> Joey <joe@example.net>\n",
    "utf-8": "René 作者 <rené@example.org> <joe@example.net>\n".encode(), "latin-1": b"Ren\xe9 <ren\xe9@example.org> Jos\xe9 <joe@example.net>\n", "byte-order-mark": b"\xef\xbb\xbfProper <joe@example.net>\n",
    "byte-order-mark-and-comment": b"\xef\xbb\xbf# Proper <joe@example.net>\n", "brackets-in-local-part": b"P <[joe]@example.net>\nQ <_joe@example.net>\nR <^joe@example.net>\n",
    "names-with-punctuation": b"P <p@example.org> Joe_ <joe@example.net>\nQ <q@example.org> Joe^ <joe@example.net>\nR <r@example.org> [Joe] <joe@example.net>\n",
    "name-with-hash": b"P <p@example.org> #Joe <joe@example.net>\n", "end-of-text": b"P\x03Q <p\x03@example.org> <joe@example.net>\n",
    "long-name": b"P" * 900 + b" <joe@example.net>\n",
    "line-of-1022": b"P" * (1022 - 18) + b" <joe@example.net>\nOther <bob@example.net>\n", "line-of-1023": b"P" * (1023 - 18) + b" <joe@example.net>\nOther <bob@example.net>\n",
    "line-of-1024": b"P" * (1024 - 18) + b" <joe@example.net>\nOther <bob@example.net>\n", "line-of-1025": b"P" * (1025 - 18) + b" <joe@example.net>\nOther <bob@example.net>\n",
    "email-after-1023-bytes": b"P" * 1100 + b" <joe@example.net>\nOther <bob@example.net>\n", "second-email-after-1023-bytes": b"Proper <joe@example.net>" + b" " * 1100 + b"<bob@example.net>\n",
    "long-comment": b"# " + b"c" * 1021 + b"Proper <joe@example.net>\nOther <bob@example.net>\n", "very-long-line": b"P" * 100000 + b" <joe@example.net>\n",
    "very-many-entries": b"".join(b"N%d <n%d@example.org> <%d@example.net>\n" % (n, n, n) for n in range(20000)) + b"Proper <joe@example.net>\n",
}


def random_mailmap(random_source):
    lines = []
    for _ in range(random_source.randrange(1, 12)):
        parts = [random_source.choice(NAMES + [b"New", b"Newer"]), b" ", b"<", random_source.choice(EMAILS + [b"new@example.org"]), b">"]
        if random_source.random() < 0.7:
            parts += [random_source.choice([b" ", b"", b"\t"]), random_source.choice(NAMES + [b""] * 10), b" ", b"<", random_source.choice(EMAILS), b">"]
        if random_source.random() < 0.15:
            del parts[random_source.randrange(len(parts))]
        lines.append(b"".join(parts) + random_source.choice([b"\n"] * 9 + [b"\r\n", b" x\n", b"\n\n"]))
    return b"".join(lines)


def mailmaps(suite):
    def build(directory):
        git_dir = init(directory)
        contents, parents = [], []
        for number, (name, email) in enumerate((name, email) for name in NAMES for email in EMAILS):
            latin = number % 7 == 3 and b"encoding ISO-8859-1\n" or b""
            other = NAMES[number * 7 % len(NAMES)] + b" <" + EMAILS[number * 11 % len(EMAILS)] + b"> 2 +0100"
            contents.append(commit(parents, author=name + b" <" + email + b"> 1 +0000", committer=other, headers=latin, message=b"%d\n" % number))
            parents = [object_id("commit", contents[-1])]
        write_pack(suite, directory, contents)
        set_head(git_dir, parents[0], "main")

    def compare(content, place):
        directory = suite.copy_of("mailmap", build)
        path = os.path.join(directory, ".mailmap")
        options = []
        if place != ".mailmap":
            path = os.path.join(directory, ".git", "other-mailmap")
            options = {"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "mailmap.file", "GIT_CONFIG_VALUE_0": path}
        try:
            if content is not None:
                write(path, content)
            suite.compare(directory, env=dict(options))
        finally:
            if os.path.lexists(path):
                os.unlink(path)

    for name, content in MAILMAPS.items():
        for place in (".mailmap", "mailmap.file"):
            yield Case(f"contract/{place}/{name}", lambda content=content, place=place: compare(content, place))
    for seed in range(1500 if suite.full else 150):
        yield Case(f"contract/.mailmap/seed-{seed}", lambda seed=seed: compare(random_mailmap(random.Random(seed)), ".mailmap"))


def small_history(suite):
    """Branches, merges, a path that changes, and a tag; made by git itself."""
    def build(directory):
        os.makedirs(directory)
        stream = []
        ages = [5, 3, 9, 1, 7, 7, 2, 8, 6, 4]
        for number in range(40):
            branch = "side" if number % 5 in (1, 2) else "main"
            title = f"commit {number}\n\nbody {number}\n\nSigned-off-by: S <s@example.net>\n"
            stream.append(f"commit refs/heads/{branch}\nmark :{number + 1}\nauthor A{number % 3} <a{number % 3}@example.net> {1000000000 + ages[number % 10] * 1000 + number} +0130\n"
                          f"committer C <c@example.net> {1000000000 + number * 100 - ages[number % 7] * 90} -0230\ndata {len(title)}\n{title}")
            if number and branch == "side" and number % 5 == 1:
                stream.append(f"from :{number}")
            if branch == "main" and number % 5 == 4:
                stream.append(f"merge :{number - 1}")
            stream.append(f"M 100644 inline file{number % 4}\ndata 3\n{number:02}\n")
        stream.append("tag v1.0\nfrom :20\ntagger T <t@example.net> 1000000000 +0000\ndata 2\nv1")
        suite.git(["init", "-q", "-b", "main", directory], os.path.dirname(directory))
        suite.git(["fast-import", "--quiet"], directory, stdin="\n".join(stream).encode() + b"\n")
        suite.git(["reset", "-q", "--hard"], directory)
        write(os.path.join(directory, ".mailmap"), "Mapped <mapped@example.org> <a1@example.net>\n")
    return build


ARGUMENTS = [
    [], ["--"], ["HEAD"], ["HEAD", "--"], ["main"], ["side", "--"], ["v1.0", "--"], ["HEAD~3", "--"], ["HEAD^2", "--"], ["side", "main", "--"], ["main", "side", "--"], ["main", "^side", "--"],
    ["side..main", "--"], ["side...main", "--"], ["--left-right", "side...main", "--"], ["--boundary", "side..main", "--"], ["--all", "--"], ["--branches", "--"], ["--tags", "--"], ["--not", "HEAD", "--"],
    ["HEAD", "HEAD", "--"], ["no-such-revision", "--"], ["HEAD:file1", "--"], ["--", "file1"], ["--", "file1", "file2"], ["--", "no-such-file"], ["--full-history", "--", "file1"], ["--follow", "--", "file1"],
    ["file1"], ["--", ":(glob)file*"], ["-n", "5", "--"], ["-3", "--"], ["-n0", "--"], ["--max-count=7", "--"], ["--skip=4", "--"], ["--reverse", "--"], ["--first-parent", "--"], ["--no-merges", "--"], ["--merges", "--"],
    ["--min-parents=2", "--"], ["--author=A1", "--"], ["--committer=C", "--"], ["--grep=commit 1", "--"], ["-i", "--grep=COMMIT 1", "--"], ["--since=2001-09-09 02:20", "--"], ["--until=2001-09-09 02:20", "--"],
    ["-S", "05", "--"], ["-G", "05", "--"], ["--no-walk", "--"], ["-g", "--"], ["--cherry-pick", "side...main", "--"], ["--simplify-by-decoration", "--"], ["--ancestry-path", "HEAD~5..HEAD", "--"], ["--exclude=refs/heads/side", "--all", "--"],
    ["--date-order", "--"], ["--author-date-order", "--"], ["--date-order", "--topo-order", "--"], ["--topo-order", "--date-order", "--"], ["--no-topo-order", "--"], ["--graph", "--"], ["--children", "--"],
    ["-p", "--"], ["--stat", "--"], ["--raw", "--"], ["--name-only", "--"], ["-z", "--"], ["--no-patch", "--"], ["-m", "-p", "--"], ["-c", "--"], ["--cc", "--"],
    ["--no-notes", "--"], ["--notes", "--"], ["--notes=other", "--"], ["--show-notes=other", "--"], ["--no-mailmap", "--"], ["--mailmap", "--"], ["--use-mailmap", "--"], ["--color=always", "--"], ["--color", "--"],
    ["--encoding=ISO-8859-1", "--"], ["--encoding=none", "--"], ["--encoding=", "--"], ["--encoding=utf8", "--"], ["--date=iso", "--"], ["--date=short", "--"], ["--date=relative", "--"], ["--date=local", "--"], ["--date=raw-local", "--"], ["--date=unix", "--"], ["--date=format:%Y", "--"],
    ["--abbrev-commit", "--"], ["--abbrev=5", "--"], ["--decorate", "--"], ["--decorate=full", "--"], ["--clear-decorations", "--"], ["--source", "--"], ["--show-signature", "--"], ["--log-size", "--"], ["--parents", "--parents", "--"],
    ["--oneline", "--"], ["--pretty=raw", "--"], ["--pretty=fuller", "--"], ["--pretty=format:%H", "--"], ["--format=%H", "--"], ["--pretty=tformat:" + FORMAT, "--"], ["--pretty=" + FORMAT, "--"], ["--pretty=format:", "--"],
    ["--pretty", "--"], ["--no-such-option", "--"], ["-", "--"], ["--stdin", "--"], ["--end-of-options", "HEAD", "--"], ["--end-of-options", "--", "--"], ["", "--"], ["HEAD", ""], ["@", "--"], ["refs/heads/main", "--"], ["--quiet", "--"], ["-L1,1:file1"],
    ["--exit-code", "--"], ["--output=written", "--"], ["--ignore-missing", "no-such-revision", "--"], ["--disk-usage", "--"], ["--filter=blob:none", "--"], ["--no-graph", "--"], ["--expand-tabs", "--"], ["--topo-order", "--reverse", "--boundary", "HEAD~3..", "--"],
]
FORMATS = ["%an%x00%ae", "%aN|%aE|%aL|%al", "%cN|%cE|%cL|%cl", "%at %ct", "%ai %cI %aD %as", "%s", "%f", "%b", "%B", "%h %p %t %T", "%d%D%S", "%G?", "%e", "%N", "%m%n%%", "%x03%x41%xzz", "%<(20)%an|%>(20)%s|%><(20)%cN", "%<(10,trunc)%s|%<|(30)%an",
           "%<(10,ltrunc)%s|%<(10,mtrunc)%s", "%w(20,2,4)%B", "%Cred%s%Creset", "%C(auto)%h", "%+s%-b% an%+d", "%(trailers)", "%(trailers:key=Signed-off-by,valueonly)", "%(decorate)", "%(describe)", "%gd %gs", "%aX %q %", "commit %m %H %P%x00%aN", FORMAT + "x", " " + FORMAT,
           FORMAT.replace("%aN", "%an"), FORMAT.replace("%cE", "%ce"), FORMAT.replace("%s", "%f"), FORMAT.replace("%P", "%p"), FORMAT.replace("%N", ""), FORMAT.replace("%x03", "%n"), FORMAT.replace("%ad", "%aD"), FORMAT.replace("%m", "%d")]


def arguments(suite):
    def compare(args, must_serve=False):
        directory = suite.copy_of("small", small_history(suite))
        writes = any(arg.startswith("--output") for arg in args)
        suite.compare(directory, args, must_serve=must_serve, unchanged=None if writes else directory)
        if writes:
            os.unlink(os.path.join(directory, "written"))

    pretty = "--pretty=format:" + FORMAT
    as_tig_orders_it = OPTIONS[:2] + ["HEAD"] + OPTIONS[2:] + [pretty, "--"]
    for name, args in (("main-view", MAIN_VIEW), ("main-view-with-head", MAIN_VIEW_HEAD), ("main-view-with-head-of-tig", as_tig_orders_it)):
        yield Case("contract/arguments/" + name, lambda args=args: compare(args, True))
    for number, args in enumerate(ARGUMENTS):
        yield Case(f"contract/arguments/{number}: {' '.join(args)[:60]}", lambda args=args: compare(OPTIONS + [pretty] + args))
    for number, text in enumerate(FORMATS):
        yield Case(f"contract/format/{number}: {text[:60]}", lambda text=text: compare(OPTIONS + ["--pretty=format:" + text, "--"]))
    for missing in OPTIONS:
        yield Case("contract/arguments/without " + missing, lambda missing=missing: compare([option for option in OPTIONS if option != missing] + [pretty, "--"]))
    yield Case("contract/arguments/none", lambda: compare([]))
    yield Case("contract/arguments/other-order", lambda: compare([pretty] + OPTIONS[::-1] + ["--"]))


def linear_history(suite, count, message=b"commit %d with a subject of an ordinary length\n"):
    def build(directory):
        git_dir = init(directory)
        contents, parents = [], []
        for number in range(count):
            contents.append(commit(parents, committer=b"C O Mitter <committer@example.net> %d +0100" % (1000000000 + number), message=message % number))
            parents = [object_id("commit", contents[-1])]
        write_pack(suite, directory, contents)
        set_head(git_dir, parents[0], "main")
    return build


def reader_goes_away(suite, bytes_read, graph):
    directory = suite.copy_of("linear-20000", linear_history(suite, 20000))
    if graph:
        suite.git(["commit-graph", "write", "--reachable"], directory)
    else:
        path = os.path.join(directory, ".git/objects/info/commit-graph")
        if os.path.exists(path):
            os.unlink(path)
    marker = f"HISTORY_READER_TEST=goes-away-{bytes_read}-{graph}-{os.getpid()}"
    environment = suite.environment(dict([marker.split("=")]))
    process = subprocess.Popen([suite.reader, *MAIN_VIEW], cwd=directory, env=environment, stdin=subprocess.DEVNULL,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True)
    if bytes_read:
        process.stdout.read(bytes_read)
    process.stdout.close()
    try:
        _, errors = process.communicate(timeout=10)
    except subprocess.TimeoutExpired:
        raise Failure("still running 10 seconds after its output was closed") from None
    finally:
        left = wait_until_gone(marker, 2)
        process.wait()
    if errors:
        raise Failure(f"not quiet after its output was closed: {errors[:300]!r}")
    if process.returncode not in (DONE, FAILED, -signal.SIGPIPE, 128 + signal.SIGPIPE):
        raise Failure(f"exit status {process.returncode} after its output was closed")
    if left:
        raise Failure(f"processes left behind after its output was closed: {left}")


RECORDING_GIT = """#!/bin/sh
# Pass everything through, and keep what is asked and answered.
log=$(mktemp "{log}/XXXXXX")
printf '%s\\n' "$*" > "$log"
case " $* " in
*" --stdin "*|*" --batch"*) tee -a "$log" | "{git}" "$@" | tee "$log.out"; exit ;;
esac
"{git}" "$@" > "$log.out"
status=$?
cat "$log.out"
exit $status
"""


def asked_commits(suite, directory, history, args=MAIN_VIEW):
    """The share of the commits in `history` that the reader mentions to git or gets from it."""
    log = suite.scratch("calls")
    os.makedirs(os.path.join(log, "bin"))
    wrapper = os.path.join(log, "bin", "git")
    write(wrapper, RECORDING_GIT.format(log=log, git=suite.git_path))
    os.chmod(wrapper, 0o755)
    _, reader = suite.compare(directory, args, env={"PATH": f"{log}/bin:/usr/bin:/bin"}, must_serve=True)
    mentioned = set()
    for name in os.listdir(log):
        if name != "bin":
            with open(os.path.join(log, name), "rb") as file:
                mentioned.update(re.findall(rb"\b[0-9a-f]{40}\b", file.read()))
    return len(mentioned & history) / len(history)


def is_not_git(suite):
    """The reader may ask git about unusual commits only."""
    directory = suite.copy_of("linear-20000", linear_history(suite, 20000))
    history = set(suite.git(["rev-list", "HEAD"], directory).stdout.split())
    share = asked_commits(suite, directory, history)
    if share > 0.01:
        raise Failure(f"asked git about {share:.1%} of the commits of a normal history")


def cases(suite):
    yield from each_odd_commit(suite)
    yield from odd_commits_in_a_row(suite)
    yield from mailmaps(suite)
    yield from arguments(suite)
    for graph in (False, True):
        for size in (0, 1, 100000):
            yield Case(f"contract/reader-goes-away/{size}{'-with-graph' if graph else ''}", lambda size=size, graph=graph: reader_goes_away(suite, size, graph))
    yield Case("contract/asks-git-rarely", lambda: is_not_git(suite))
