"""A reader that lets git do the work, to test the tests: `reader.py FAULT ARGUMENTS...`.

With the fault `none` it does what SPEC.md asks for, apart from being independent of git and fast;
with `leaves-what-it-may` too, but it leaves to git what it need not support.
Every other fault is a mistake that the tests have to find.
"""

import os
import re
import signal
import subprocess
import sys
import tempfile
import time

GIT = os.environ["HISTORY_READER_REAL_GIT"]
RECORD_END = re.compile(rb"\x03\n(?=commit . [0-9a-f]{40})")
RECORD = re.compile(rb"(commit . ([0-9a-f]+) ?[^\0]*)\0([^\0]*)\0([^\0]*)\0(.*)\0([^\0]*)\Z", re.DOTALL)
DATE = re.compile(rb"(-?\d+) ([+-]\d+)\Z")


def git(*args, question=b""):
    return subprocess.run([GIT, *args], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, input=question).stdout


def leave(status, reason):
    if reason:
        sys.stderr.write(reason + "\n")
        sys.stderr.flush()
    os._exit(status)


def write(output):
    view = memoryview(output)
    while view:
        view = view[os.write(1, view[:1 << 20]):]


def whole_records(output):
    if output.endswith(b"\x03"):
        return len(output)
    return max((match.end() for match in RECORD_END.finditer(output)), default=0)


# Faults that change what git is asked for: they return the arguments, and change the environment.

def with_arguments(change):
    return lambda args: change(list(args))


def with_variable(name, value):
    def change(args):
        os.environ[name] = value
        return args
    return change


def main_worktree(args):
    os.chdir(os.path.join(git("rev-parse", "--path-format=absolute", "--git-common-dir").decode().strip(), ".."))
    return args


def mailmap_of_current_directory(args):
    if os.path.exists(".mailmap"):
        os.environ.update({"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "mailmap.file", "GIT_CONFIG_VALUE_0": os.path.abspath(".mailmap")})
    return args


def without_owner_check(args):
    os.environ.pop("GIT_TEST_ASSUME_DIFFERENT_OWNER", None)
    return args


def default_arguments(args):
    return args[:7] + ["--"] if len(args) > 7 else args


QUESTIONS = {
    "order-by-date": with_arguments(lambda args: ["--date-order" if arg == "--topo-order" else arg for arg in args]),
    "only-first-parents": with_arguments(lambda args: ["--first-parent", *args]),
    "mailmap-ignored": with_arguments(lambda args: [arg.replace("%aN <%aE>", "%an <%ae>").replace("%cN <%cE>", "%cn <%ce>") for arg in args]),
    "mailmap-ignored-for-committer": with_arguments(lambda args: [arg.replace("%cN <%cE>", "%cn <%ce>") for arg in args]),
    "mailmap-file-ignored": with_arguments(lambda args: args), "mailmap-of-current-directory": mailmap_of_current_directory,
    "newline-at-the-end": with_arguments(lambda args: [arg.replace("=format:", "=tformat:") for arg in args]),
    "replacements-ignored": with_variable("GIT_NO_REPLACE_OBJECTS", "1"), "grafts-ignored": with_variable("GIT_GRAFT_FILE", "/dev/null"),
    "home-settings-ignored": with_variable("GIT_CONFIG_GLOBAL", "/dev/null"), "other-worktree": main_worktree, "owner-ignored": without_owner_check,
    "arguments-ignored": default_arguments,
}


# Faults in single records: they get the parts of a record and the commit, and return the parts.

def raw_commit(name, cache={}):
    if not cache:
        answer = git("cat-file", "--batch", question=git("rev-list", "HEAD"))
        position = 0
        while position < len(answer):
            header, _, _ = answer[position:position + 200].partition(b"\n")
            words = header.split()
            if len(words) != 3:
                position += len(header) + 1
                continue
            begin = position + len(header) + 1
            cache[words[0]] = answer[begin:begin + int(words[2])]
            position = begin + int(words[2]) + 1
    return cache.get(name, b"")


def in_dates(change):
    def fault(parts, raw):
        for index in (2, 3):
            match = DATE.search(parts[index])
            if match:
                line = re.search(rb"(?m)^%s [^\n]*" % (b"author" if index == 2 else b"committer"), raw)
                parts[index] = parts[index][:match.start()] + change(match.group(1), match.group(2), line.group(0) if line else b"")
        return parts
    return fault


def date_too_large(seconds, zone, line):
    digits = re.search(rb"> *(\d{19,}) ", line)
    return (digits.group(1) if digits else seconds) + b" " + zone


def in_subject(change):
    def fault(parts, raw):
        parts[4] = change(parts[4], raw)
        return parts
    return fault


def text_after_nul(subject, raw):
    message = raw.partition(b"\n\n")[2].lstrip(b"\n").partition(b"\n\n")[0]
    return message.replace(b"\0", b" ").replace(b"\n", b" ").rstrip() if b"\0" in message else subject


def subject_as_stored(subject, raw):
    headers, _, message = raw.partition(b"\n\n")
    return message.partition(b"\n")[0] if b"\nencoding " in headers else subject


def mailmap_with_case(parts, raw):
    for index, key in ((2, b"author"), (3, b"committer")):
        line = re.search(rb"(?m)^%s ([^<\n]*[^< \n]|) ?<([^>\n]*)>" % key, raw)
        if line and line.group(2) != line.group(2).lower() and b"> " in parts[index]:
            parts[index] = line.group(1) + b" <" + line.group(2) + b"> " + parts[index].rpartition(b"> ")[2]
    return parts


def first_author(parts, raw):
    line = re.search(rb"(?m)^author ([^<\n]*?) *<([^>\n]*)>", raw)
    if raw.partition(b"\n\n")[0].count(b"\nauthor ") > 1 and line and b"> " in parts[2]:
        parts[2] = line.group(1) + b" <" + line.group(2) + b"> " + parts[2].rpartition(b"> ")[2]
    return parts


def headers_in_continuation(parts, raw):
    match = re.search(rb"(?m)^ author ([^\n]*>)", raw.partition(b"\n\n")[0])
    if match and b"> " in parts[2]:
        parts[2] = match.group(1) + b" " + parts[2].rpartition(b"> ")[2]
    return parts


def without_notes(parts, raw):
    return parts[:5] + [b""]


def parents_once(parts, raw):
    words = parts[0].split(b" ")
    parts[0] = b" ".join(words[:3] + list(dict.fromkeys(words[3:])))
    return parts


RECORDS = {
    "timezone-without-zeros": in_dates(lambda seconds, zone, line: seconds + b" " + zone[:1] + (zone[1:].lstrip(b"0") or b"0")),
    "timezone-minus-zero": in_dates(lambda seconds, zone, line: seconds + b" " + (b"-0000" if line.endswith(b"-0000") else zone)),
    "date-too-large": in_dates(date_too_large), "date-of-32-bits": in_dates(lambda seconds, zone, line: b"%d " % (int(seconds) & 0xffffffff) + zone),
    "encoding-ignored": in_subject(subject_as_stored),
    "invalid-utf-8-replaced": in_subject(lambda subject, raw: subject.decode("utf-8", "replace").encode()),
    "subject-of-one-line": in_subject(lambda subject, raw: raw.partition(b"\n\n")[2].lstrip(b"\n").partition(b"\n")[0] if b"\nencoding" not in raw and b"\0" not in raw else subject),
    "unicode-spaces-stripped": in_subject(lambda subject, raw: subject.decode("utf-8", "surrogateescape").strip().encode("utf-8", "surrogateescape")),
    "text-after-nul": in_subject(text_after_nul), "subject-cut-off": in_subject(lambda subject, raw: subject[:4096]),
    "end-of-text-dropped": in_subject(lambda subject, raw: subject.replace(b"\x03", b"")),
    "mailmap-with-case": mailmap_with_case, "first-author-of-two": first_author, "headers-in-continuation": headers_in_continuation, "parents-once": parents_once, "notes-ignored": without_notes,
}


def broken_record(fault, record):
    end = record[len(record.rstrip(b"\n")):] if record.endswith(b"\x03\n") else b""
    body = record[:len(record) - len(end)]
    if not body.endswith(b"\x03") or not (match := RECORD.match(body[:-1])):
        return record
    parts = [match.group(1), match.group(2), match.group(3), match.group(4), match.group(5), match.group(6)]
    changed = RECORDS[fault](parts, raw_commit(match.group(2)))
    return b"\0".join([changed[0], *changed[2:]]) + b"\x03" + end


# Faults in the list of records.

def records_of(output):
    positions = [0, *(match.end() for match in RECORD_END.finditer(output)), len(output)]
    return [output[begin:end] for begin, end in zip(positions, positions[1:])]


def joined(records):
    return b"\n".join(record.rstrip(b"\n") for record in records)


def other_parent_first(records):
    """Topological order, but the last parent comes first."""
    by_name = {record.split(b" ", 3)[2].partition(b"\0")[0]: record for record in records}
    parents = {name: list(dict.fromkeys(record.partition(b"\0")[0].split()[3:])) for name, record in by_name.items()}
    children = {}
    for name in parents:
        for parent in parents[name]:
            children[parent] = children.get(parent, 0) + 1
    queue, result = [name for name in parents if name not in children], []
    while queue:
        name = queue.pop()
        result.append(by_name[name])
        for parent in reversed(parents[name]):
            children[parent] -= 1
            if not children[parent] and parent in by_name:
                queue.append(parent)
    return result


def without_newer_than_graph(records):
    path = git("rev-parse", "--git-path", "objects/info/commit-graph").decode().strip()
    if os.path.exists(path):
        with open(path, "rb") as file:
            graph = file.read()
        while records and bytes.fromhex(records[0].split(b" ", 3)[2].partition(b"\0")[0].decode()) not in graph:
            records = records[1:]
    return records


LISTS = {
    "last-commit-missing": lambda records: records[:-1], "only-10000-commits": lambda records: records[:10000], "a-commit-twice": lambda records: records[:3] + records[2:],
    "other-parent-first": other_parent_first, "newer-than-graph-missing": without_newer_than_graph,
    "roots-missing": lambda records: [record for record in records if len(record.partition(b"\0")[0].split()) > 3] or records[:1],
}


# Faults in how the program ends.

def start_and_leave(**options):
    subprocess.Popen(["sleep", "20"], stdin=subprocess.DEVNULL, start_new_session=True, **options)


def may_be_left(args):
    """Whether SPEC.md allows to leave it to git, roughly."""
    args = [arg for arg in args if arg != "HEAD"]
    usual = args[:6] == ["--encoding=UTF-8", "--topo-order", "--date=raw", "--parents", "--no-color", "--show-notes"] and args[7:] == ["--"]
    formats = git("rev-parse", "--is-bare-repository", "--is-shallow-repository", "--show-object-format").split()
    settings = git("config", "--includes", "--name-only", "--get-regexp", r"^(log|i18n|notes|core\.notesref|core\.commitgraph|extensions|remote\..*\.promisor)")
    variables = [name for name in os.environ if name.startswith("GIT_") and name not in ("GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_PAGER", "GIT_EDITOR")
                 and not name.startswith(("GIT_CONFIG", "GIT_DISCOVERY_", "GIT_TEST_", "GIT_AUTHOR_", "GIT_COMMITTER_"))]
    grafts = git("rev-parse", "--git-path", "info/grafts").decode().strip()
    return (not usual or formats != [b"false", b"false", b"sha1"] or settings or variables or os.path.exists(grafts)
            or git("for-each-ref", "refs/notes", "refs/replace"))


def any_commit_is_missing():
    """Whether a parent is missing, also of a commit outside the history."""
    objects = dict(line.split()[:2] for line in git("cat-file", "--batch-all-objects", "--batch-check").splitlines())
    commits = b"".join(name + b"\n" for name, kind in objects.items() if kind == b"commit")
    headers = re.findall(rb"(?m)^tree [0-9a-f]{40}\n((?:parent [0-9a-f]{40}\n)+)", git("cat-file", "--batch", question=commits))
    return any(parent not in objects for parent in b"".join(headers).split()[1::2])


def before(fault, args):
    if fault == "leaves-what-it-may" and may_be_left(args):
        leave(3, "not supported")
    if fault == "always-left-to-git":
        leave(3, "not today")
    if fault == "left-if-any-commit-is-missing" and any_commit_is_missing():
        leave(3, "a commit is missing")
    if fault == "left-without-reason-if-merges" and git("rev-list", "--merges", "-1", "HEAD"):
        leave(3, "")
    if fault == "process-left-behind":
        start_and_leave(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, close_fds=False)
    if fault == "daemon-left-behind":
        start_and_leave(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if fault == "writes-into-repository":
        with open(os.path.join(git("rev-parse", "--absolute-git-dir").decode().strip() or ".", "history-reader-cache"), "w"):
            pass
    if fault == "asks-git-for-everything":
        os.environ["PATH_GIT"] = "1"


def after(fault, output, status):
    """What the program prints and its exit status, if git has printed `output`."""
    failed = status != 0
    if fault == "status-0-when-git-fails" and failed:
        return output[:whole_records(output)], 0
    if fault == "status-0-after-half-of-the-history" and failed and output:
        return output, 0
    if fault == "never-ends-when-git-fails" and failed:
        time.sleep(3600)
    if fault == "crash-with-invalid-utf-8":
        try:
            output.decode()
        except UnicodeDecodeError:
            os.kill(os.getpid(), signal.SIGABRT)
    if fault == "exit-status-1" and failed:
        return b"", 1
    if fault == "panics-when-git-fails" and failed:
        leave(101, "thread 'main' panicked at src/x.rs:1:1:\nindex out of bounds")
    records = records_of(output)
    if fault == "output-with-status-3" and len(records) > 30:
        return joined(records[:5]), 3
    if fault == "commit-too-many-with-status-4" and failed and output:
        return output[:whole_records(output)] + b"\n" * (not output.endswith(b"\n")) + b"commit > " + b"1" * 40 + b" \0A <a> 1 +0000\0A <a> 1 +0000\0x\0\0\x03", 4
    if fault == "half-a-record-with-status-4" and failed and output:
        return output[:whole_records(output) - 30], 4
    if fault == "status-4-without-output" and failed and not output:
        return b"", 4
    if fault in LISTS and not failed and output:
        return joined(LISTS[fault](records)), 0
    if fault in RECORDS:
        output = b"".join(broken_record(fault, record) for record in records)
    if not failed:
        return output, 0
    whole = output[:whole_records(output)]
    return (whole, 4) if whole else (b"", 3)


def main():
    fault, args = sys.argv[1], sys.argv[2:]
    before(fault, args)
    if fault == "mailmap-file-ignored":
        os.environ.update({"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "mailmap.file", "GIT_CONFIG_VALUE_0": "/no/such/file"})
    if fault in QUESTIONS:
        args = QUESTIONS[fault](args)
    # Shows whether git prints anything from uninitialized memory, which cannot be tested.
    os.environ["MALLOC_PERTURB_"] = "165"
    program = "git" if os.environ.pop("PATH_GIT", None) else GIT
    errors = tempfile.TemporaryFile()  # noqa: SIM115
    process = subprocess.Popen([program, "log", *args], stdout=subprocess.PIPE, stderr=errors)
    begun = b""
    try:
        if fault == "none":
            # In pieces, for the largest repositories.
            while len(begun) < 1 << 24 and (chunk := process.stdout.read1(1 << 20)):
                begun += chunk
            while len(begun) >= 1 << 24:
                end = whole_records(begun[:-1])
                write(begun[:end])
                begun = begun[end:]
                while len(begun) < 1 << 24 and (chunk := process.stdout.read1(1 << 20)):
                    begun += chunk
                main.has_written = True
        rest, git_status = process.stdout.read(), process.wait()
        errors.seek(0)
        messages = errors.read()
        if fault == "leaves-what-it-may" and b"error: Could not read " in messages:
            leave(3, "a commit is missing")
        missing = re.findall(rb"commit ([0-9a-f]+) exists in commit-graph but not in the object database", messages)
        if any(name in begun + rest for name in missing):
            # Git 2.43 ends the history there, as if it were complete.
            git_status = 128
        output, status = after(fault, begun + rest, git_status)
        if status == 3 and getattr(main, "has_written", False):
            status = 4
        write(output)
        leave(status, "git fails" if status else "")
    except BrokenPipeError:
        process.kill()
        process.wait()
        if fault == "noise-when-output-is-closed":
            leave(1, "Broken pipe")
        if fault == "goes-on-when-output-is-closed":
            time.sleep(3600)
        os._exit(0)


main()
