#!/usr/bin/env python3
"""Compare how fast terminal UIs for Git start and load the history of a repository.

    bench/compare-tuis.py [--size 160x50] [--runs 5] [--idle 1] REPO NAME=COMMAND...

    bench/compare-tuis.py ~/src/git tig=/usr/bin/tig tig-rs=target/release/tig-rs gitui=gitui \\
        lazygit=lazygit "tig-rs-nograph=env TIGRC_USER=nograph.tigrc target/release/tig-rs"

Every tool runs in a pseudo terminal with an empty HOME, in random order.  Medians of:

    first   seconds until the commit at HEAD is on the screen (gitui: in its log tab)
    loaded  seconds until the tool and its git processes stop using the CPU
    cpu     CPU seconds of the tool and its git processes
    tool    peak private memory of the tool in MB (without mapped files such as pack files)
    total   the same including the git processes that run at the same time

Linux only.  Use a clone: gitui stores its settings in the repository, and they are deleted.
"""
import argparse
import fcntl
import os
import pty
import random
import select
import shlex
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import termios
import time

TICKS_PER_SECOND = os.sysconf("SC_CLK_TCK")
PAGE_MB = os.sysconf("SC_PAGE_SIZE") / 1e6
SAMPLE_SECONDS = 0.02
TIMEOUT_SECONDS = 900
LAZYGIT_CONFIG = "disableStartupPopups: true\nupdate:\n  method: never\ngit:\n  autoFetch: false\n"


def process_tree(pid):
    pids = [pid]
    for parent in pids:
        try:
            for task in os.listdir(f"/proc/{parent}/task"):
                with open(f"/proc/{parent}/task/{task}/children") as children:
                    pids += map(int, children.read().split())
        except (FileNotFoundError, ProcessLookupError):
            pass
    return pids


def cpu_ticks(pid):
    try:
        with open(f"/proc/{pid}/stat") as stat:
            return sum(map(int, stat.read().rsplit(")", 1)[1].split()[11:15]))
    except (FileNotFoundError, ProcessLookupError):
        return 0


def private_mb(pid):
    try:
        with open(f"/proc/{pid}/statm") as statm:
            _, resident, shared, *_ = map(int, statm.read().split())
        return (resident - shared) * PAGE_MB
    except (FileNotFoundError, ProcessLookupError):
        return 0


def measure(command, repo, head, size, idle_seconds, home):
    gitui_settings = os.path.join(repo, ".git", "gitui")
    if os.path.exists(gitui_settings):
        os.remove(gitui_settings)  # it would reopen the tab of the last run
    is_gitui = os.path.basename(command[-1]) == "gitui"
    env = {**os.environ, "HOME": home, "XDG_CONFIG_HOME": f"{home}/.config", "TERM": "xterm-256color"}

    start_read, start_write = os.pipe()
    pid, tty = pty.fork()
    if pid == 0:
        os.read(start_read, 1)
        os.chdir(repo)
        os.execvpe(command[0], command, env)
    fcntl.ioctl(tty, termios.TIOCSWINSZ, struct.pack("HHHH", size[1], size[0], 0, 0))
    start = time.perf_counter()
    os.write(start_write, b"x")

    first = None
    output = b""
    ticks, busy_until, sampled, tool_mb, total_mb = 0, 0.0, 0.0, 0.0, 0.0
    while True:
        if select.select([tty], [], [], 0.002)[0]:
            try:
                data = os.read(tty, 1 << 16)
            except OSError:
                break
            if b"\x1b[6n" in data:
                os.write(tty, b"\x1b[1;1R")
            if b"\x1b[c" in data:
                os.write(tty, b"\x1b[?62;c")
            if first is None:
                output += data
                if is_gitui and b"Unstaged" in output:
                    os.write(tty, b"2")
                    is_gitui = False
                if head in output:
                    first = time.perf_counter() - start
        now = time.perf_counter() - start
        if now - sampled >= SAMPLE_SECONDS:
            sampled = now
            pids = process_tree(pid)
            memory = [private_mb(p) for p in pids]
            tool_mb, total_mb = max(tool_mb, memory[0]), max(total_mb, sum(memory))
            new_ticks = sum(map(cpu_ticks, pids))
            if new_ticks - ticks > 1:
                ticks, busy_until = new_ticks, now
            if first is not None and now - max(busy_until, first) > idle_seconds:
                break
            if now > TIMEOUT_SECONDS:
                break

    os.kill(pid, signal.SIGTERM)
    time.sleep(0.05)
    try:
        os.kill(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    os.close(tty)
    os.close(start_read)
    os.close(start_write)
    usage = os.wait4(pid, 0)[2]
    if os.path.exists(gitui_settings):
        os.remove(gitui_settings)
    if first is None:
        sys.exit(f"{shlex.join(command)}: the commit at HEAD never appeared")
    return first, max(busy_until, first), usage.ru_utime + usage.ru_stime, tool_mb, total_mb


def absolute_paths(command):
    """The tools run in REPO, so resolve relative paths, also in VAR=path arguments of env."""
    def resolve(word):
        prefix, _, path = word.rpartition("=")
        if os.path.exists(path):
            path = os.path.abspath(path)
        return f"{prefix}={path}" if prefix else path
    return [resolve(word) for word in shlex.split(command)]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--size", default="160x50", help="columns x lines")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--idle", type=float, default=1, help="seconds without CPU use that count as loaded")
    parser.add_argument("repo")
    parser.add_argument("tools", nargs="+", metavar="NAME=COMMAND")
    args = parser.parse_args()
    repo = os.path.abspath(args.repo)
    size = tuple(map(int, args.size.split("x")))
    tools = {name: absolute_paths(command) for name, command in (tool.split("=", 1) for tool in args.tools)}
    head = subprocess.check_output(["git", "-C", repo, "rev-parse", "HEAD"])[:7]
    subprocess.run(["git", "-C", repo, "log", "--format=%H"], stdout=subprocess.DEVNULL, check=True)  # warm the cache

    with tempfile.TemporaryDirectory() as home:
        os.makedirs(f"{home}/.config/lazygit")
        with open(f"{home}/.config/lazygit/config.yml", "w") as config:
            config.write(LAZYGIT_CONFIG)
        results = {name: [] for name in tools}
        for _ in range(args.runs):
            for name in random.sample(list(tools), len(tools)):
                results[name].append(measure(tools[name], repo, head, size, args.idle, home))

    print(f"{'':16}{'first s':>9}{'loaded s':>10}{'cpu s':>9}{'tool MB':>9}{'total MB':>10}")
    for name, runs in results.items():
        first, loaded, cpu, tool, total = map(statistics.median, zip(*runs))
        print(f"{name:16}{first:9.3f}{loaded:10.3f}{cpu:9.3f}{tool:9.1f}{total:10.1f}")


if __name__ == "__main__":
    main()
