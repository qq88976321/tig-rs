"""Run a program in a terminal of its own, and know what is on the screen."""

import contextlib
import fcntl
import os
import pty
import re
import select
import signal
import struct
import subprocess
import termios
import time

# As little as possible, so that following what is drawn is easy.
TERMINFO = ("plain|a simple terminal, am, cols#100, lines#30, bel=^G, clear=\\E[H\\E[2J, cr=\\r, cub1=\\b, cud1=\\n, "
            "cup=\\E[%i%p1%d;%p2%dH, ed=\\E[J, el=\\E[K, home=\\E[H, ind=\\n,\n")
SEQUENCE = re.compile(rb"\x1b\[([0-9;?]*)([A-Za-z])|\x1b[()].|\x1b[=>78]|([^\x1b])", re.DOTALL)
UNFINISHED = re.compile(rb"\x1b(\[[0-9;?]*|[()])?$")


def install_terminfo(directory):
    """Returns the variables that select the simple terminal."""
    source = os.path.join(directory, "plain.terminfo")
    with open(source, "w") as file:
        file.write(TERMINFO)
    subprocess.run(["tic", "-x", "-o", os.path.join(directory, "terminfo"), source], check=True)
    return {"TERM": "plain", "TERMINFO": os.path.join(directory, "terminfo")}


class Terminal:
    def __init__(self, command, cwd, environment, rows=30, columns=100):
        self.rows, self.columns = rows, columns
        self.lines = [[" "] * columns for _ in range(rows)]
        self.row = self.column = 0
        self.rest = b""
        self.status, self.has_ended = None, False
        self.started = time.monotonic()
        self.pid, self.descriptor = pty.fork()
        if self.pid == 0:
            try:
                fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", rows, columns, 0, 0))
                os.chdir(cwd)
                os.execvpe(command[0], command, {**environment, "LINES": str(rows), "COLUMNS": str(columns)})
            finally:
                os._exit(127)

    def text(self):
        return "\n".join("".join(line).rstrip() for line in self.lines)

    def draw(self, data):
        data = self.rest + data
        cut = UNFINISHED.search(data)
        self.rest = data[cut.start():] if cut else b""
        for match in SEQUENCE.finditer(data[:cut.start()] if cut else data):
            numbers, command, character = match.groups()
            if command:
                self.control(command, [int(number) for number in numbers.split(b";") if number.isdigit()])
            elif character:
                self.put(character)

    def control(self, command, numbers):
        if command == b"H":
            row, column = (numbers + [1, 1])[:2] if numbers else (1, 1)
            self.row, self.column = min(row, self.rows) - 1, min(column, self.columns) - 1
        elif command == b"K":
            self.lines[self.row][self.column:] = [" "] * (self.columns - self.column)
        elif command == b"J":
            first = 0 if numbers == [2] else self.row + 1
            if first:
                self.control(b"K", [])
            for row in range(first, self.rows):
                self.lines[row] = [" "] * self.columns

    def put(self, character):
        if character == b"\r":
            self.column = 0
        elif character == b"\n":
            if self.row == self.rows - 1:
                self.lines = self.lines[1:] + [[" "] * self.columns]
            else:
                self.row += 1
        elif character == b"\b":
            self.column = max(0, self.column - 1)
        elif character >= b" ":
            if self.column == self.columns:
                self.column = 0
                self.put(b"\n")
            self.lines[self.row][self.column] = character.decode("latin-1")
            self.column += 1

    def read(self, seconds):
        """Read once; false at the end of the output or after `seconds`."""
        if not select.select([self.descriptor], [], [], max(0, seconds))[0]:
            return False
        try:
            data = os.read(self.descriptor, 1 << 16)
        except OSError:
            data = b""
            self.has_ended = True
        self.draw(data)
        return bool(data)

    def read_for(self, seconds):
        deadline = time.monotonic() + seconds
        while (left := deadline - time.monotonic()) > 0:
            if not self.read(left) and self.has_ended:
                break

    def wait_for(self, condition, seconds=30):
        """Whether `condition(text)` becomes true; `condition` can also be a text to look for."""
        if isinstance(condition, str):
            wanted = condition
            condition = lambda text: wanted in text  # noqa: E731
        deadline = time.monotonic() + seconds
        while not condition(self.text()):
            if not self.read(deadline - time.monotonic()):
                return condition(self.text())
        return True

    def settle(self, quiet=0.3, seconds=30):
        """Wait until nothing has been drawn for a while."""
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline and self.read(quiet):
            pass

    def send(self, keys):
        os.write(self.descriptor, keys.encode())

    def wait_for_exit(self, seconds):
        """The time until the program has ended, or `None`."""
        begin = time.monotonic()
        while time.monotonic() < begin + seconds:
            if self.descriptor is not None:
                self.read(0.005)
            else:
                time.sleep(0.005)
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                self.status = os.waitstatus_to_exitcode(status)
                return time.monotonic() - begin
        return None

    def hang_up(self):
        os.close(self.descriptor)
        self.descriptor = None

    def close(self):
        if self.status is None:
            with contextlib.suppress(ProcessLookupError, ChildProcessError):
                os.kill(self.pid, signal.SIGKILL)
                self.status = os.waitstatus_to_exitcode(os.waitpid(self.pid, 0)[1])
        if self.descriptor is not None:
            self.hang_up()
