"""Write repositories without git, as git refuses to create the odd ones."""

import hashlib
import os
import struct
import zlib

EMPTY_TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
IDENT = b"A U Thor <author@example.net> 1000000000 +0000"
TYPES = {"commit": 1, "tree": 2, "blob": 3, "tag": 4}


def as_bytes(value):
    return value if isinstance(value, bytes) else value.encode()


def object_id(kind, data):
    return hashlib.sha1(b"%s %d\0" % (kind.encode(), len(data)) + data).hexdigest()


def commit(parents=(), author=IDENT, committer=IDENT, message=b"subject\n", headers=b"", tree=EMPTY_TREE):
    lines = [b"tree " + as_bytes(tree)] + [b"parent " + as_bytes(parent) for parent in parents]
    lines += [b"author " + as_bytes(author), b"committer " + as_bytes(committer)]
    return b"\n".join(lines) + b"\n" + as_bytes(headers) + b"\n" + as_bytes(message)


def init(directory, bare=False, config=""):
    """An ordinary, empty repository; returns its git directory."""
    git_dir = directory if bare else os.path.join(directory, ".git")
    for name in ("objects/info", "objects/pack", "refs/heads", "refs/tags", "info"):
        os.makedirs(os.path.join(git_dir, name))
    write(os.path.join(git_dir, "HEAD"), "ref: refs/heads/main\n")
    write(os.path.join(git_dir, "config"), "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n"
          f"\tbare = {str(bare).lower()}\n\tlogallrefupdates = true\n" + config)
    return git_dir


def write(path, content):
    with open(path, "wb") as file:
        file.write(as_bytes(content))


def set_head(git_dir, commit_id, branch=None):
    if branch:
        write(os.path.join(git_dir, "refs/heads", branch), commit_id + "\n")
        write(os.path.join(git_dir, "HEAD"), f"ref: refs/heads/{branch}\n")
    else:
        write(os.path.join(git_dir, "HEAD"), commit_id + "\n")


def loose_path(git_dir, name):
    return os.path.join(git_dir, "objects", name[:2], name[2:])


def write_loose(git_dir, data, kind="commit"):
    name = object_id(kind, data)
    path = loose_path(git_dir, name)
    if not os.path.exists(path):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        write(path, zlib.compress(b"%s %d\0" % (kind.encode(), len(data)) + data, 1))
        os.chmod(path, 0o444)
    return name


def pack(contents, kind="commit"):
    """A pack without deltas."""
    data = bytearray(struct.pack(">4sII", b"PACK", 2, len(contents)))
    for content in contents:
        size = len(content)
        byte = TYPES[kind] << 4 | size & 15
        size >>= 4
        while size:
            data.append(byte | 0x80)
            byte, size = size & 0x7f, size >> 7
        data.append(byte)
        data += zlib.compress(content, 1)
    return bytes(data) + hashlib.sha1(data).digest()


def write_pack(suite, directory, contents, kind="commit"):
    if contents:
        suite.git(["index-pack", "--stdin"], directory, stdin=pack(contents, kind))
