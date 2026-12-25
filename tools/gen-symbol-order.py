#!/usr/bin/env python3
"""Generate tools/symbol-order.txt, the linker's function layout for the tig-rs binary.

Why: a page of the executable costs resident memory as soon as one byte of it is used, and
the kernel maps file pages in 64 kB windows around every fault.  With the default layout
(functions in compilation order) the ~90 kB of code that a start-up executes are spread
over the whole 550 kB of text, so nearly all of it becomes resident.  The order file makes
the linker (lld, `--symbol-ordering-file`, see build.rs) put the functions that every run
needs next to each other, then the ones shared by several views, then the view specific
ones; code that no scenario below executes (error paths, rarely used commands) is kept
apart and never paged in.  Only the placement of functions changes, not the code.

How: every scenario is run under `valgrind --tool=callgrind --dump-instr=yes` inside a pty
(`script`) and the executed instruction addresses are mapped to the symbols of the binary.
The functions that no scenario executes form one block; the executed ones are placed
behind it, ending where the text ends (and, if that is cheaper, some in front of it), in
the order that a model of the kernel's fault-around finds cheapest: see optimize().
Functions that are not in the file (added after it was generated) land behind the listed
ones, next to the code every run needs instead of far away from it.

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


GRAIN = 64          # executed code is recorded in units of this many bytes
PAGE = 4096
WINDOW = 16         # pages the kernel maps around a file fault (fault_around_bytes = 64 kB)
CHILD_CODE = ("2io10child_main", "2io10child_exec")
# How much a kB of each scenario counts in the layout.  The small scenarios are where the
# fixed footprint is all there is; help is the tightest against the C binary.
WEIGHTS = {"help": 1.5, "startup-tiny": 1.0, "status": 1.0, "tree": 0.8, "blame": 0.3, "refs": 0.3}
OTHER_WEIGHT = 0.1
# What the page cache holds the binary in decides what a fault maps, and that differs from
# link to link: (pages per folio, share).  Single pages or small folios; 64 kB folios (`cp`,
# parts of a fresh link); 128 kB ones (now and then).
FOLIOS = ((1, 0.45), (16, 0.40), (32, 0.15))


def optimize(order, masks, symbols, touched, weights, names, text_offset, file_page, restarts=2, steps=50000):
    """Lay out the text: returns (head, tail), the executed functions to place before and
    after the block of functions that no scenario executes (`order`: the executed functions,
    lowest address first).

    What a scenario costs is not the pages it executes but what the kernel maps around them
    (mm/memory.c, do_fault_around(); mm/filemap.c, filemap_map_pages(); Linux 6.18):

    * a fault maps the 64 kB window around it.  The windows are aligned in the address
      space, i.e. at a random offset in the text (ASLR), and cut off at the end of the
      mapping; a window that would begin before the mapping is not cut off but begins with
      the mapping, so executing anything on the first page of the text maps its first 16
      pages whatever the offset;
    * every large folio of the page cache that the window reaches into is mapped whole.
      Which folios there are depends on how the file got into the cache: `cp` leaves 64 kB
      folios aligned in the file, a link a different mixture of 4 kB to 128 kB ones every
      time (FOLIOS).

    So every border between executed and unused code costs 30 kB (single pages) to 60 kB
    (64 kB folios) on average and up to 124 kB, and the cheapest layout for a scenario is
    one run of code that ends where the mapping ends: the code every run needs at the very
    end, next to .init/.fini/.plt, in front of it what most scenarios need, and so on.  What
    the best nesting is, and whether something is better off at the start of the text, is
    left to a search: the expected size of the mapped text (mean over the 16 window offsets
    and the folio sizes), weighted over the scenarios, is minimised by simulated annealing
    over the order of the *groups* of functions used by the same set of scenarios (the
    unused functions are one more group), starting from the given order.  Deterministic
    (fixed seed).  `file_page`: index of the text's first page in the file.

    The model is exact for single pages and an upper bound for large folios: there, a page
    of a folio that an earlier fault mapped does not fault any more, so its window does
    not count, and which page of a folio runs first the profile does not tell.  (Tried:
    averaging with the lower bound, and minimising the risk of exceeding a per-scenario
    budget instead of the mean.  Both measured worse than this.)

    A function counts as touched from its first to its last executed byte (holes of whole
    pages inside one function are rare).  For one window offset and folio size the pages
    whose execution maps page q are a range [lowest[q], highest[q]], so with the running
    count of touched pages a layout is evaluated with two table look-ups per scenario."""
    import math
    import random
    import numpy as np

    n = len(order)
    hot = set(order)
    slot = {i: k for k, i in enumerate(order)}
    aligned = lambda i: (symbols[i][1] + 15) & ~15
    cold_size = sum(aligned(i) for i in range(len(symbols)) if i not in hot)
    # index n: the unused functions; index n + 1: .init/.fini/.plt behind the last function
    sizes = np.array([aligned(i) for i in order] + [cold_size], dtype=np.int64)
    per_scenario = []
    for used in touched:
        mask = np.zeros(n + 2, dtype=bool)
        low = np.zeros(n + 2, dtype=np.int64)
        high = np.zeros(n + 2, dtype=np.int64)
        mask[n + 1] = True
        for i, grains in used.items():
            k = slot[i]
            mask[k] = True
            low[k] = min(grains) * GRAIN
            high[k] = max(low[k], min(max(grains) * GRAIN + GRAIN, symbols[i][1]) - 1)
        per_scenario.append((mask, low, high))

    groups = [[n]]                   # the unused block, then runs with the same scenario set
    for k, i in enumerate(order):
        if len(groups) > 1 and masks[order[groups[-1][-1]]] == masks[i]:
            groups[-1].append(k)
        else:
            groups.append([k])
    groups = [np.array(group, dtype=np.int64) for group in groups]

    # The kernel model.  The mapping begins with the page of the first function and ends
    # behind .init/.fini/.plt (0x60 bytes).
    page_count = (text_offset + int(sizes.sum()) + 0x60) // PAGE + 1
    every_page = np.arange(page_count)
    lowest, highest, share_of = [], [], []
    for folio, share in FOLIOS:
        for offset in range(WINDOW):
            begin = np.maximum((every_page + offset) // WINDOW * WINDOW - offset, 0)
            end = np.minimum(begin + WINDOW, page_count)
            begin = np.maximum((begin + file_page) // folio * folio - file_page, 0)
            end = np.minimum(-(-(end + file_page) // folio) * folio - file_page, page_count)
            # executing page p maps [begin[p], end[p]); both are monotonic in p
            lowest.append(np.searchsorted(end, every_page, side="right"))
            highest.append(np.searchsorted(begin, every_page, side="right"))
            share_of.append(share / WINDOW)
    lowest, highest, share_of = np.array(lowest), np.array(highest), np.array(share_of)
    scenario_weights = np.array(weights)
    tail_marker = np.array([n + 1], dtype=np.int64)

    def cost(group_order, detail=False):
        perm = np.concatenate([groups[g] for g in group_order] + [tail_marker])
        ends = text_offset + np.cumsum(sizes[perm[:-1]])
        start = np.concatenate(([text_offset], ends))        # by position in the layout
        running = np.zeros((len(per_scenario), page_count + 1), dtype=np.int16)
        for row, (mask, low, high) in enumerate(per_scenario):
            selected = mask[perm]
            func = perm[selected]
            begin = start[selected]
            first = (begin + low[func]) // PAGE
            last = (begin + high[func]) // PAGE
            delta = np.bincount(first, minlength=page_count) - np.bincount(last + 1, minlength=page_count + 1)[:page_count]
            running[row, 1:] = np.cumsum(np.cumsum(delta) > 0)
        mapped = (running[:, highest] > running[:, lowest]).sum(axis=2)       # scenario x state
        mean = mapped @ share_of
        total = float(mean @ scenario_weights)
        return (total, mean, mapped.max(axis=1)) if detail else total

    rng = random.Random(20261225)
    count = len(groups)
    initial = list(range(count))
    first_total, first, _ = cost(initial, True)
    best, best_order = first_total, initial
    t0, t1 = 1.5, 0.01
    for _ in range(restarts):
        current_order = initial[:]
        current = first_total
        for step in range(steps):
            temperature = t0 * (t1 / t0) ** (step / steps)
            candidate = current_order[:]
            kind = rng.random()
            if kind < 0.5:
                group = candidate.pop(rng.randrange(count))
                candidate.insert(rng.randrange(count), group)
            elif kind < 0.8:
                a, b = rng.randrange(count), rng.randrange(count)
                candidate[a], candidate[b] = candidate[b], candidate[a]
            else:
                a, b = sorted((rng.randrange(count), rng.randrange(count)))
                candidate[a:b + 1] = candidate[a:b + 1][::-1]
            value = cost(candidate)
            if value <= current or rng.random() < math.exp((current - value) / temperature):
                current_order, current = candidate, value
                if current < best:
                    best, best_order = current, current_order[:]
    _, last, worst = cost(best_order, True)
    print("layout: expected kB of text mapped per scenario, all at the end -> optimised (worst case)", file=sys.stderr)
    for name, a, b, c in zip(names, first, last, worst):
        print("  %-14s %5d -> %5d  (%d)" % (name, a * PAGE // 1024, b * PAGE // 1024, c * PAGE // 1024), file=sys.stderr)
    split = best_order.index(0)
    head = [order[k] for g in best_order[:split] for k in groups[g]]
    tail = [order[k] for g in best_order[split + 1:] for k in groups[g]]
    return head, tail


def text_page_offset(binary, column=3):
    """Offset of .text within its first page (`column=4`: index of that page in the file)."""
    out = subprocess.run(["readelf", "-SW", binary], capture_output=True, text=True, check=True).stdout
    for line in out.splitlines():
        parts = line.replace("[", " ").replace("]", " ").split()
        if len(parts) > 3 and parts[1] == ".text":
            return int(parts[column], 16) % PAGE if column == 3 else int(parts[column], 16) // PAGE
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--repo", default=os.environ.get("BENCH_REPO", "/home/user/upstream/bench-git"))
    parser.add_argument("--binary", default=os.path.join(ROOT, "target", "release", "tig-rs"))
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
        touched = []
        todo = scenarios(tiny, dirty, os.path.realpath(options.repo), work)
        for bit, (name, cwd, stdin, lines, args, tigrc) in enumerate(todo):
            profile = os.path.join(work, name + ".cg")
            run_callgrind(binary, profile, cwd, stdin, lines, args, tigrc, work)
            used = {}
            for address in executed_addresses(profile, binary):
                i = bisect.bisect_right(starts, address) - 1
                if i >= 0 and address < symbols[i][0] + symbols[i][1]:
                    used.setdefault(i, set()).add((address - symbols[i][0]) // GRAIN)
            # The code a spawned child runs before it execs runs in the address space of tig
            # (CLONE_VM), but valgrind follows the parent only.
            for i, (_, size, symbol) in enumerate(symbols):
                if any(marker in symbol for marker in CHILD_CODE):
                    used.setdefault(i, set()).update(range((size + GRAIN - 1) // GRAIN))
            for i in used:
                masks[i] = masks.get(i, 0) | (1 << bit)
            touched.append(used)
            print("%-14s %4d functions, %7d bytes" % (name, len(used), sum(symbols[i][1] for i in used)), file=sys.stderr)

        # Starting point: most widely used first; functions used by the same set of scenarios
        # stay together, sets that include the earlier (small) scenarios first.
        def key(i):
            mask = masks[i]
            low_first = int(format(mask, "0%db" % len(todo))[::-1], 2)
            return (-bin(mask).count("1"), -low_first, symbols[i][0])

        order = sorted(masks, key=key)[::-1]
        weights = [WEIGHTS.get(name, OTHER_WEIGHT) for name, *_ in todo]
        head, tail = optimize(order, masks, symbols, touched, weights, [name for name, *_ in todo], text_page_offset(binary),
                              text_page_offset(binary, 4))
        used = set(order)
        cold = [i for i in range(len(symbols)) if i not in used]
        with open(options.output, "w") as f:
            f.write("# Generated by tools/gen-symbol-order.py -- do not edit.  See that script and build.rs.\n")
            f.write("# Executed functions at both ends of the text, the ones no profiled scenario executes between.\n")
            seen = set()
            for i in head + cold + tail:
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
