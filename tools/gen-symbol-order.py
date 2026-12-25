#!/usr/bin/env python3
"""Generate tools/symbol-order.txt, the linker's function layout for the tig binary.

Why: a page of the executable costs resident memory as soon as one byte of it is used, and
the kernel maps file pages in 64 kB windows around every fault.  With the default layout
(functions in compilation order) the ~90 kB of code that a start-up executes are spread
over the whole 550 kB of text, so nearly all of it becomes resident.  The order file makes
the linker (lld, `--symbol-ordering-file`, see build.rs) put the functions that every run
needs next to each other, then the ones shared by several views, then the view specific
ones; code that no scenario below executes (error paths, rarely used commands) is kept
apart and never paged in.  Only the placement of functions changes, not the code.

How: every scenario is run under `valgrind --tool=callgrind --dump-instr=yes` inside a pty
(`script`), the executed instruction addresses are mapped to the symbols of the binary and
the symbols are sorted by (number of scenarios using them, set of scenarios, address).

The executed functions are placed at the *end* of the text, the most widely used last, after
all the functions that were not executed: the end is where the linker puts `.init`, `.fini`
and `.plt`, which every run touches anyway, and functions that are not in the file (added
after it was generated) land there too, next to the hot code instead of far away from it.

Usage:  cargo build --release && tools/gen-symbol-order.py [--repo DIR] [--binary PATH]
        cargo build --release          # relink with the new order
The file is keyed by mangled symbol names, which contain compiler/crate hashes: regenerate
it after a toolchain update or larger code changes (a stale file is harmless, entries that
no longer exist are ignored and the layout degrades towards the default one).

Needs: valgrind, script(1), git and a large repository (default: $BENCH_REPO or
/home/user/upstream/bench-git, a git.git clone as used by bench/run-bench.sh).
"""
import argparse
import bisect
import os
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)


def rep(n, line):
    return [line] * n


def scenarios(tiny, dirty, repo, work):
    """(name, cwd, stdin file or None, script lines, tig arguments, tigrc or None)."""
    nograph = os.path.join(work, "nograph.tigrc")
    with open(nograph, "w") as f:
        f.write("set main-view = line-number:no,interval=5 id:no date:default author:full "
                "commit-title:yes,graph=no,refs,overflow=no\n")
    logp = os.path.join(work, "logp")
    with open(logp, "wb") as f:
        subprocess.run(["git", "log", "-p", "-n", "150", "--no-color"], cwd=repo, stdout=f, check=True)
    page = rep(20, ":move-page-down") + rep(20, ":move-page-up")
    return [
        # The small scenarios come first: they define the common core.
        ("startup-tiny", tiny, None, [], [], None),
        ("help", tiny, None, [":view-help", ":move-last-line"], [], None),
        ("status", repo, None, [], ["status"], None),
        ("blame", repo, None, [":move-last-line"], ["blame", "Makefile"], None),
        ("tree", repo, None, [":view-tree", ":move-last-line"], ["-n", "1"], None),
        ("refs", repo, None, [":move-last-line"], ["refs"], None),
        ("main", repo, None, page + [":move-last-line"] + rep(20, ":move-up"), ["-n", "4000"], None),
        ("main-nograph", repo, None, page, ["-n", "4000"], nograph),
        ("main-search", repo, None, [":search zzzznomatchzzzz", ":move-last-line"], ["-n", "2000"], None),
        ("log", repo, None, [":move-last-line"] + page, ["log", "-n", "300"], None),
        ("diff", repo, None, [":move-last-line"] + page, ["show", "v2.40.0..v2.40.1"], None),
        ("pager", repo, logp, [":move-last-line"] + page, [], None),
        ("grep", repo, None, [":move-last-line"], ["grep", "-e", "strbuf_addf"], None),
        ("stage", dirty, None, [":view-status", ":move-last-line", ":enter", ":view-close", ":view-stash", ":view-close",
                               ":view-refs", ":view-close", ":view-diff", ":view-close", ":view-log"], [], None),
    ]


def run_callgrind(binary, out, cwd, stdin, lines, args, tigrc, work):
    script = os.path.join(work, "script")
    with open(script, "w") as f:
        f.write("".join(line + "\n" for line in lines) + ":quit\n")
    env = dict(os.environ)
    for name in ("TIGRC", "TIGRC_USER", "TIG_TRACE", "GIT_DIR", "GIT_WORK_TREE"):
        env.pop(name, None)
    env.update(LANG="en_US.UTF-8", LC_ALL="en_US.UTF-8", TERM="xterm-256color", LINES="50", COLUMNS="160",
               HOME=os.path.join(work, "home"), TIGRC_SYSTEM="", TZ="UTC", PAGER="cat", EDITOR="true",
               TIG_SCRIPT=script)
    if tigrc:
        env["TIGRC_USER"] = tigrc
    quoted = " ".join("'%s'" % a for a in args)
    redirect = "<'%s'" % stdin if stdin else "</dev/tty"
    command = ("valgrind --tool=callgrind --dump-instr=yes --callgrind-out-file='%s' '%s' %s %s 2>/dev/null"
               % (out, binary, quoted, redirect))
    subprocess.run(["script", "-qfec", command, "/dev/null"], cwd=cwd, env=env,
                   stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if not os.path.exists(out):
        sys.exit("callgrind produced no output for %s" % out)


def executed_addresses(profile, binary):
    """Addresses (relative to the object) of the instructions executed in `binary`."""
    ob_re = re.compile(r"^c?ob=\((\d+)\)(?: (.*))?")
    objects = {}
    current = None
    address = 0
    skip = False
    result = set()
    with open(profile) as f:
        for line in f:
            c = line[:1]
            if c in "0123456789+-*":
                field = line.split(None, 1)[0]
                if field[0] == "+":
                    address += int(field[1:], 0)
                elif field[0] == "-":
                    address -= int(field[1:], 0)
                elif field[0] != "*":
                    address = int(field, 0)
                if skip:
                    skip = False        # the cost line of a call: inclusive cost of the callee
                elif current == binary:
                    result.add(address)
            elif line.startswith("ob=") or line.startswith("cob="):
                m = ob_re.match(line)
                if m.group(2):
                    objects[m.group(1)] = m.group(2)
                if line[0] == "o":
                    current = objects[m.group(1)]
            elif line.startswith("calls="):
                skip = True
    return result


def text_symbols(binary):
    out = subprocess.run(["nm", "-S", "--defined-only", binary], capture_output=True, text=True, check=True).stdout
    symbols = []
    for line in out.splitlines():
        parts = line.split()
        if len(parts) == 4 and parts[2] in "tT":
            symbols.append((int(parts[0], 16), int(parts[1], 16), parts[3]))
        elif len(parts) == 3 and parts[1] in "tT":
            symbols.append((int(parts[0], 16), 0, parts[2]))     # C runtime start-up code
    symbols.sort()
    # Symbols without a size extend to the next symbol.
    for i, (address, size, name) in enumerate(symbols):
        if size == 0 and i + 1 < len(symbols):
            symbols[i] = (address, min(symbols[i + 1][0] - address, 256), name)
    return symbols


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--repo", default=os.environ.get("BENCH_REPO", "/home/user/upstream/bench-git"))
    parser.add_argument("--binary", default=os.path.join(ROOT, "target", "release", "tig"))
    parser.add_argument("--output", default=os.path.join(HERE, "symbol-order.txt"))
    parser.add_argument("--keep", action="store_true", help="keep the work directory (profiles)")
    options = parser.parse_args()
    binary = os.path.realpath(options.binary)

    work = tempfile.mkdtemp(prefix="tig-order-")
    try:
        os.mkdir(os.path.join(work, "home"))
        tiny = os.path.join(work, "tiny")
        git = ["git", "-c", "user.email=b@example.com", "-c", "user.name=bench", "-c", "init.defaultBranch=master"]
        subprocess.run(git + ["init", "-q", tiny], check=True)
        with open(os.path.join(tiny, "a"), "w") as f:
            f.write("a\n")
        subprocess.run(git + ["add", "a"], cwd=tiny, check=True)
        subprocess.run(git + ["commit", "-qm", "one"], cwd=tiny, check=True)
        dirty = os.path.join(work, "dirty")                # something for the status/stage views
        shutil.copytree(tiny, dirty, symlinks=True)
        with open(os.path.join(dirty, "a"), "a") as f:
            f.write("b\n")

        symbols = text_symbols(binary)
        starts = [s[0] for s in symbols]
        masks = {}
        todo = scenarios(tiny, dirty, os.path.realpath(options.repo), work)
        for bit, (name, cwd, stdin, lines, args, tigrc) in enumerate(todo):
            profile = os.path.join(work, name + ".cg")
            run_callgrind(binary, profile, cwd, stdin, lines, args, tigrc, work)
            used = set()
            for address in executed_addresses(profile, binary):
                i = bisect.bisect_right(starts, address) - 1
                if i >= 0 and address < symbols[i][0] + symbols[i][1]:
                    used.add(i)
            for i in used:
                masks[i] = masks.get(i, 0) | (1 << bit)
            print("%-14s %4d functions, %7d bytes" % (name, len(used), sum(symbols[i][1] for i in used)), file=sys.stderr)

        # Most widely used first; functions used by the same set of scenarios stay together,
        # sets that include the earlier (small) scenarios first.
        def key(i):
            mask = masks[i]
            low_first = int(format(mask, "0%db" % len(todo))[::-1], 2)
            return (-bin(mask).count("1"), -low_first, symbols[i][0])

        order = sorted(masks, key=key)
        used = set(order)
        cold = [i for i in range(len(symbols)) if i not in used]
        with open(options.output, "w") as f:
            f.write("# Generated by tools/gen-symbol-order.py -- do not edit.  See that script and build.rs.\n")
            f.write("# Functions no profiled scenario executes, then the executed ones, most widely used last.\n")
            seen = set()
            for i in cold + order[::-1]:
                name = symbols[i][2]
                if name not in seen:
                    seen.add(name)
                    f.write(name + "\n")
        print("%s: %d of %d functions executed, %d bytes of %d" % (
            options.output, len(order), len(symbols), sum(symbols[i][1] for i in order), sum(s[1] for s in symbols)),
            file=sys.stderr)
    finally:
        if options.keep:
            print("work directory: " + work, file=sys.stderr)
        else:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
