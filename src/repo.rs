//! repo.c / repo.h — repository information (`git rev-parse`), index state.

use crate::string::{BString, Rev};
use crate::util::{Global, StatusCode};

/// `struct repo_info` (`REPO_INFO`).  `repo_ref` = `char[SIZEOF_REF]`, `repo_str` =
/// `char[SIZEOF_STR]` (keep the C size limits when storing), `repo_rev` = [`Rev`].
#[derive(Clone, Debug, Default)]
pub struct RepoInfo {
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
pub const REPO_INFO: [&str; 10] =
    ["head", "head_id", "remote", "upstream", "cdup", "prefix", "git_dir", "worktree", "exec_dir", "is_inside_work_tree"];

static REPO: Global<RepoInfo> = Global::new(RepoInfo::new());

/// `struct repo_info repo`.
#[inline]
pub fn repo() -> &'static mut RepoInfo {
    REPO.get()
}

pub fn load_repo_info() -> StatusCode {
    todo!("load_repo_info")
}

pub fn load_repo_head() -> StatusCode {
    todo!("load_repo_head")
}

/// `struct index_diff`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct IndexDiff {
    pub staged: i32,
    pub unstaged: i32,
    pub untracked: i32,
}

/// C `index_diff(diff, untracked, count_all, files)`; `files` `None` is C `NULL`.
pub fn index_diff(diff: &mut IndexDiff, untracked: bool, count_all: bool, files: Option<&[BString]>) -> bool {
    todo!("index_diff")
}

pub fn update_index() -> bool {
    todo!("update_index")
}
