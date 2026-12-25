// Copyright (c) 2006-2026 Jonas Fonseca <jonas.fonseca@gmail.com>
// Modified: ported from C to Rust for tig-rs by qq88976321, 2026-12-25.
//
// This program is free software; you can redistribute it and/or
// modify it under the terms of the GNU General Public License as
// published by the Free Software Foundation; either version 2 of
// the License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.

//! repo.c / repo.h — repository information (`git rev-parse`), index state.

use crate::argv::{argv_append_array, Argv};
use crate::io::{io_done, io_error, io_get, io_run, io_run_bg, io_run_load, Io, IO_RD};
use crate::refdb::add_ref;
use crate::string::{cstr, prefixcmp, string_ncopy, BString, Rev};
use crate::tig::{SIZEOF_REF, SIZEOF_REV, SIZEOF_STR};
use crate::util::{Global, StatusCode, SUCCESS};

const REPO_INFO_GIT_DIR: &str = "--git-dir";
const REPO_INFO_WORK_TREE: &str = "--is-inside-work-tree";
const REPO_INFO_SHOW_CDUP: &str = "--show-cdup";
const REPO_INFO_SHOW_PREFIX: &str = "--show-prefix";
const REPO_INFO_SYMBOLIC_HEAD: &str = "--symbolic-full-name";
const REPO_INFO_RESOLVED_HEAD: &str = "HEAD";
const REPO_INFO_REMOTE: &str = "--abbrev-ref";

/// `repo_object_format`: the hash algorithm of the repository; the value is the length of
/// an id.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum RepoObjectFormat {
    #[default]
    Sha1 = 40,
    Sha256 = 64,
}

/// `REPO_INFO_SIZEOF_REV`: holds a hash ID of the repository and an ending NUL.
#[inline]
pub fn repo_sizeof_rev() -> usize {
    repo().object_format as usize + 1
}

/// `NULL_ID`: the all-zero id of the repository's hash algorithm.
#[inline]
pub fn null_id() -> &'static [u8] {
    const ZEROS: &[u8; 64] = b"0000000000000000000000000000000000000000000000000000000000000000";

    &ZEROS[..repo().object_format as usize]
}

/// `struct repo_info` (`REPO_INFO`).  `repo_ref` = `char[SIZEOF_REF]`, `repo_str` =
/// `char[SIZEOF_STR]` (keep the C size limits when storing), `repo_rev` = [`Rev`].
#[derive(Clone, Debug, Default)]
pub struct RepoInfo {
    pub object_format: RepoObjectFormat,
    pub head: BString,
    pub head_id: Rev,
    pub remote: BString,
    pub upstream: BString,
    pub cdup: BString,
    pub prefix: BString,
    pub git_dir: BString,
    pub worktree: BString,
    pub exec_dir: BString,
    pub is_inside_work_tree: bool,
}

impl RepoInfo {
    pub const fn new() -> RepoInfo {
        RepoInfo {
            /* defaults to SHA-1 as older Git versions don't have extensions.objectFormat */
            object_format: RepoObjectFormat::Sha1,
            head: Vec::new(),
            head_id: Rev::new(),
            remote: Vec::new(),
            upstream: Vec::new(),
            cdup: Vec::new(),
            prefix: Vec::new(),
            git_dir: Vec::new(),
            worktree: Vec::new(),
            exec_dir: Vec::new(),
            is_inside_work_tree: false,
        }
    }
}

/// `REPO_INFO` field names in declaration order (the `%(repo:<name>)` variables).
pub const REPO_INFO: [&str; 11] =
    ["object_format", "head", "head_id", "remote", "upstream", "cdup", "prefix", "git_dir", "worktree", "exec_dir", "is_inside_work_tree"];

static REPO: Global<RepoInfo> = Global::new(RepoInfo::new());

/// `struct repo_info repo`.
#[inline]
pub fn repo() -> &'static mut RepoInfo {
    REPO.get()
}

/// `struct repo_info_state`: the `git rev-parse` arguments whose output is still expected
/// (C: a pointer walking the NULL-terminated argv).
struct RepoInfoState<'a> {
    argv: &'a [&'a [u8]],
}

/// Is `name` a full commit id (C: `namelen == REPO_INFO_SIZEOF_REV - 1 && iscommit(name)`)?
/// The repository info is read before the object format is known, so the id may be of
/// either format.
fn is_full_commit_id(name: &[u8]) -> Option<RepoObjectFormat> {
    let format = match name.len() {
        40 => RepoObjectFormat::Sha1,
        64 => RepoObjectFormat::Sha256,
        _ => return None,
    };

    name.iter().all(|c| c.is_ascii_hexdigit()).then_some(format)
}

/// C `read_repo_info(name, namelen, value, valuelen, data)`.
fn read_repo_info(name: &[u8], state: &mut RepoInfoState<'_>) -> StatusCode {
    let name = cstr(name);
    let arg: &[u8] = match state.argv.split_first() {
        Some((arg, rest)) => {
            state.argv = rest;
            arg
        }
        None => b"",
    };
    let repo = repo();

    if arg == REPO_INFO_GIT_DIR.as_bytes() {
        string_ncopy(&mut repo.git_dir, SIZEOF_STR, name);
    } else if arg == REPO_INFO_WORK_TREE.as_bytes() {
        /* This can be 3 different values depending on the
         * version of git being used. If git-rev-parse does not
         * understand --is-inside-work-tree it will simply echo
         * the option else either "true" or "false" is printed.
         * Default to true for the unknown case. */
        repo.is_inside_work_tree = name != b"false";
    } else if arg == REPO_INFO_SHOW_CDUP.as_bytes() {
        string_ncopy(&mut repo.cdup, SIZEOF_STR, name);
        if repo.is_inside_work_tree {
            string_ncopy(&mut repo.exec_dir, SIZEOF_STR, name);
        }
    } else if arg == REPO_INFO_SHOW_PREFIX.as_bytes() {
        /* Some versions of Git does not emit anything for --show-prefix
         * when the user is in the repository root directory. Try to detect
         * this special case by looking at the emitted value. If it looks
         * like a commit ID and there's no cdup path assume that no value
         * was emitted. */
        if repo.cdup.is_empty() && (is_full_commit_id(name).is_some() || name == REPO_INFO_RESOLVED_HEAD.as_bytes()) {
            return read_repo_info(name, state);
        }

        string_ncopy(&mut repo.prefix, SIZEOF_STR, name);
    } else if arg == REPO_INFO_RESOLVED_HEAD.as_bytes() {
        if name != REPO_INFO_RESOLVED_HEAD.as_bytes() {
            /* The object format is only read from the Git config, after the user's
             * options: take it from the id of HEAD when there is one, so that the head ref
             * added below and the options see the right id length. */
            if is_full_commit_id(name) == Some(RepoObjectFormat::Sha256) {
                repo.object_format = RepoObjectFormat::Sha256;
            }
            string_ncopy(&mut repo.head_id, SIZEOF_REV, name);
        }
    } else if arg == REPO_INFO_SYMBOLIC_HEAD.as_bytes() {
        if prefixcmp(name, b"refs/heads/") == 0 {
            let head = &name["refs/heads/".len()..];

            string_ncopy(&mut repo.head, SIZEOF_REF, head);
            /* add_ref() may look at the repo info itself: hand it copies. */
            let head_id = repo.head_id;
            let upstream = repo.upstream.clone();
            let head = repo.head.clone();
            add_ref(&head_id, name, &upstream, &head);
        }
        state.argv = state.argv.get(1..).unwrap_or(&[]);
    } else if arg == REPO_INFO_REMOTE.as_bytes() {
        /* C: string_ncopy(repo.remote, name, sep - name), which copies all of `name` when
         * there is no '/' (the length wraps around). */
        let sep = name.iter().position(|&c| c == b'/').unwrap_or(name.len());

        string_ncopy(&mut repo.remote, SIZEOF_REF, &name[..sep]);
        string_ncopy(&mut repo.upstream, SIZEOF_REF, name);
        state.argv = state.argv.get(1..).unwrap_or(&[]);
    }

    SUCCESS
}

/// C `reload_repo_info(rev_parse_argv)`.
fn reload_repo_info(rev_parse_argv: &[&[u8]]) -> StatusCode {
    let mut io = Io::new();
    let mut state = RepoInfoState { argv: &rev_parse_argv[2..] };

    io_run_load(&mut io, rev_parse_argv, b"\n", &mut |name, _value| read_repo_info(name, &mut state))
}

pub fn load_repo_info() -> StatusCode {
    let rev_parse_argv = argv![
        "git",
        "rev-parse",
        REPO_INFO_GIT_DIR,
        REPO_INFO_WORK_TREE,
        REPO_INFO_SHOW_CDUP,
        REPO_INFO_SHOW_PREFIX,
        REPO_INFO_RESOLVED_HEAD,
        REPO_INFO_SYMBOLIC_HEAD,
        "HEAD",
    ];

    *repo() = RepoInfo::new();
    reload_repo_info(&rev_parse_argv)
}

pub fn load_repo_head() -> StatusCode {
    let rev_parse_remote_argv = argv!["git", "rev-parse", REPO_INFO_REMOTE, "@{upstream}"];
    let rev_parse_argv = argv!["git", "rev-parse", REPO_INFO_RESOLVED_HEAD, REPO_INFO_SYMBOLIC_HEAD, "HEAD"];

    repo().remote.clear();
    repo().upstream.clear();
    reload_repo_info(&rev_parse_remote_argv);
    repo().head.clear();
    repo().head_id.clear();
    reload_repo_info(&rev_parse_argv)
}

/*
 * Git index utils.
 */

/// `struct index_diff`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct IndexDiff {
    pub staged: i32,
    pub unstaged: i32,
    pub untracked: i32,
}

pub fn update_index() -> bool {
    let update_index_argv = argv!["git", "update-index", "-q", "--unmerged", "--refresh"];

    io_run_bg(&update_index_argv, Some(&repo().exec_dir))
}

/// C `index_diff(diff, untracked, count_all, files)`; `files` `None` is C `NULL`.
pub fn index_diff(diff: &mut IndexDiff, untracked: bool, count_all: bool, files: Option<&[BString]>) -> bool {
    let untracked_arg = if !untracked {
        "--untracked-files=no"
    } else if count_all {
        "--untracked-files=all"
    } else {
        "--untracked-files=normal"
    };
    let status_argv = argv!["git", "status", "--porcelain", "-z", untracked_arg, "--"];
    let mut argv = Argv::new();
    let mut io = Io::new();
    let mut ok = true;

    *diff = IndexDiff::default();

    /* Run in the current directory so relative pathspecs in the file
     * arguments resolve like they do for the views, which do not use
     * repo.exec_dir either (e.g. the main view). */
    if !argv_append_array(&mut argv, &status_argv)
        || files.map_or(false, |files| !argv_append_array(&mut argv, files))
        || !io_run(&mut io, IO_RD, None, &[], &argv)
    {
        return false;
    }

    drop(argv);

    while let Some(buf) = io_get(&mut io, 0, true) {
        ok = buf.len() > 3;
        if !ok {
            break;
        }

        if buf[0] == b'?' {
            diff.untracked += 1;
        }
        /* Ignore staged but unmerged entries. */
        else if buf[0] != b' ' && buf[0] != b'U' && buf[1] != b'U' {
            diff.staged += 1;
        }
        if buf[1] != b' ' && buf[1] != b'?' {
            diff.unstaged += 1;
        }
        if !count_all && diff.staged != 0 && diff.unstaged != 0 && (!untracked || diff.untracked != 0) {
            break;
        }

        /* Skip source filename in rename */
        if buf[0] == b'R' {
            io_get(&mut io, 0, true);
        }
    }

    if io_error(&io) != 0 {
        ok = false;
    }

    io_done(&mut io);
    ok
}
