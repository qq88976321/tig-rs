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

//! blame.c / blame.h — the blame view.

use crate::argv::argv_append;
use crate::diff::{diff_view, open_diff_view};
use crate::display::view_is_displayed;
use crate::draw::redraw_view_from;
use crate::io::{encoding_arg, io_done, io_get, io_run, io_run_buf, Io, IO_RD};
use crate::keys::get_view_key;
use crate::line::LINE_DEFAULT;
use crate::main_view::open_main_view;
use crate::options::{diff_context_arg, diff_prefix_arg, ignore_space_arg, opt, opt_cmdline_args, word_diff_arg};
use crate::parse::{get_path, parse_blame_header, parse_blame_info, BlameCommit, BlameHeader};
use crate::repo::{null_id, repo, repo_sizeof_rev};
use crate::request::*;
use crate::string::{atoi, cstr, prefixcmp, strchr, strcmp, string_concat_path, string_copy_rev, string_ncopy, string_rev_is_null, BString, Rev};
use crate::tig::{usage, SIZEOF_REF, SIZEOF_STR};
use crate::types::{ViewColumnType, COMMIT_ORDER_REVERSE, FILENAME_AUTO, FILENAME_NO};
use crate::util::{detach, Global, StatusCode, ERROR_OUT_OF_MEMORY, SUCCESS};
use crate::view::*;

/*
 * Blame backend
 */

/// `struct blame_history_state`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlameHistoryState {
    /// SHA1 ID.
    pub id: Rev,
    /// Name of file (C: pointer into the `get_path()` cache).
    pub filename: Option<&'static [u8]>,
}

/// `static struct view_history blame_view_history`
static BLAME_VIEW_HISTORY: Global<ViewHistory<BlameHistoryState>> = Global::new(ViewHistory::new());

/// `blame->commit == NULL`
const NO_COMMIT: u32 = u32::MAX;

/// `struct blame`: the row type of the blame view (16 bytes; the line text lives in the row
/// store's arena, the commit in [`BLAME_COMMITS`]).
#[derive(Clone, Copy)]
struct Blame {
    /// C: `struct blame_commit *` shared by all lines of the commit.
    commit: u32,
    lineno: u32,
    text: TextRef,
}

/// The `struct blame_commit`s referenced by the rows of the blame view (C: one `calloc()`
/// per commit, found again by scanning all lines of the view).
///
/// The commits are kept outside the private state: the state is zeroed whenever the view is
/// (re)opened, but the rows of the previous load stay around until `begin_update()` actually
/// resets the view (`blame_open()` may fail before that) and they keep referring to their
/// commits, exactly like the C lines keep their pointers.
struct BlameCommits {
    commits: Vec<BlameCommit>,
    /// Open addressing hash table of indices into `commits`, keyed by commit id.  Replaces
    /// C's linear search through all view lines in `get_blame_commit()`.
    table: Vec<u32>,
}

static BLAME_COMMITS: Global<BlameCommits> = Global::new(BlameCommits { commits: Vec::new(), table: Vec::new() });

impl BlameCommits {
    #[inline]
    fn hash(id: &[u8]) -> usize {
        /* The id is hex text: fold the first 16 characters. */
        let mut hash = 0u64;
        for &c in id.iter().take(16) {
            hash = (hash.rotate_left(5) ^ c as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        (hash ^ (hash >> 29)) as usize
    }

    fn clear(&mut self) {
        self.commits.clear();
        self.table.clear();
    }

    fn rehash(&mut self, size: usize) {
        let mask = size - 1;

        self.table.clear();
        self.table.resize(size, NO_COMMIT);
        for (index, commit) in self.commits.iter().enumerate() {
            let mut slot = Self::hash(&commit.id) & mask;

            while self.table[slot] != NO_COMMIT {
                slot = (slot + 1) & mask;
            }
            self.table[slot] = index as u32;
        }
    }

    /// The commit with the given (40 character) id; created when it is not known yet.
    fn get(&mut self, id: &[u8]) -> u32 {
        if (self.commits.len() + 1) * 2 > self.table.len() {
            let size = (self.table.len() * 2).max(64);
            self.rehash(size);
        }

        let mask = self.table.len() - 1;
        let mut slot = Self::hash(id) & mask;

        loop {
            let index = self.table[slot];

            if index == NO_COMMIT {
                break;
            }
            if self.commits[index as usize].id.as_bytes() == id {
                return index;
            }
            slot = (slot + 1) & mask;
        }

        let index = self.commits.len() as u32;

        self.commits.push(BlameCommit { id: Rev::from_bytes(id), ..BlameCommit::default() });
        self.table[slot] = index;
        index
    }
}

/// `blame->commit` (C: the pointer; valid until the view is reset).
#[inline]
fn blame_commit(blame: &Blame) -> Option<&'static BlameCommit> {
    if blame.commit == NO_COMMIT {
        None
    } else {
        BLAME_COMMITS.get().commits.get(blame.commit as usize).map(|commit| detach(commit))
    }
}

/// `struct blame_state`: the blame view's private state.
#[derive(Debug, Default)]
pub struct BlameState {
    /// The commit currently being read (C: `struct blame_commit *`): index into the commit
    /// store.
    pub commit: Option<usize>,
    pub header: BlameHeader,
    /// `char author[SIZEOF_STR]`
    pub author: BString,
    /// `char committer[SIZEOF_STR]`
    pub committer: BString,
    pub auto_filename_display: bool,
    pub filename: Option<&'static [u8]>,
    /// The history state for the current view is cached in the view
    /// state so it always matches what was used to load the current blame
    /// view.
    pub history_state: BlameHistoryState,
}

fn blame_update_file_name_visibility(view: V) {
    let state = view.private::<BlameState>();
    let Some(column) = get_view_column(view, ViewColumnType::FILE_NAME) else {
        return;
    };

    column.hidden = column.opt.file_name.display == FILENAME_NO
        || (column.opt.file_name.display == FILENAME_AUTO && !state.auto_filename_display);
}

/// `blame_ops.open`: Open and read in all view content.
fn blame_open(view: V, flags: OpenFlags) -> StatusCode {
    let mut view = view;
    let state = view.private::<BlameState>();
    let env = view.env();

    if is_initial_view(view) {
        /* Finish validating and setting up blame options */
        if opt().file_args.is_null() || opt().file_args.len() > 1 {
            usage(b"Invalid number of options to blame");
        }

        if !opt_cmdline_args().is_null() {
            opt().blame_options = opt_cmdline_args().take();
        }

        if opt().commit_order == COMMIT_ORDER_REVERSE {
            argv_append(&mut opt().blame_options, b"--reverse");
        }

        /*
         * flags (like "--max-age=123") and bottom limits (like "^foo")
         * will be passed as-is, and retained even if we re-blame from
         * a parent.
         *
         * Positive start points (like "HEAD") are placed only in
         * view->env->ref, which may be later overridden. We must
         * ensure there's only one of these.
         */
        if !opt().rev_args.is_null() {
            for i in 0..opt().rev_args.len() {
                let arg: &'static [u8] = detach(opt().rev_args[i].as_slice());
                let first = arg.first().copied().unwrap_or(0);

                if first == b'-' || first == b'^' {
                    argv_append(&mut opt().blame_options, arg);
                } else if env.ref_.is_empty() {
                    string_ncopy(&mut env.ref_, SIZEOF_STR, arg);
                } else {
                    usage(b"Invalid number of options to blame");
                }
            }
        }
    }

    if !opt().blame_options.is_null() {
        for option in opt().blame_options.iter() {
            if prefixcmp(option, b"-C") != 0 {
                continue;
            }
            state.auto_filename_display = true;
        }
    }

    blame_update_file_name_visibility(view);

    if env.file.is_empty() && opt().file_args.len() == 1 {
        let file_arg: BString = opt().file_args[0].clone();
        let ls_tree_argv = argv![
            "git",
            "ls-tree",
            "-d",
            "-z",
            if !env.ref_.is_empty() { env.ref_.as_slice() } else { b"HEAD".as_slice() },
            &file_arg
        ];
        let mut buf = BString::new();

        /* Check that opt_file_args[0] is not a directory */
        if !io_run_buf(&ls_tree_argv, &mut buf, SIZEOF_STR, None, false) {
            let prefix: &[u8] = if file_arg.first() == Some(&b'/') { b"" } else { cstr(&repo().prefix) };

            if !string_concat_path(&mut env.file, SIZEOF_STR, prefix, &file_arg) {
                return error!("Failed to setup the blame view");
            }
        } else if is_initial_view(view) {
            return error!("Cannot blame %s", &file_arg);
        }
    }

    if env.file.is_empty() {
        return error!("No file chosen, press %s to open tree view", get_view_key(view, REQ_VIEW_TREE));
    }

    {
        /* C: the array points at view->env->ref and view->env->file. */
        let ref_: BString = env.ref_.clone();
        let file: BString = env.file.clone();
        let exec_dir: BString = repo().exec_dir.clone();
        let blame_argv = argv!["git", "blame", encoding_arg(), "%(blameargs)", "-p", &ref_, "--", &file];

        let code = begin_update(view, Some(cstr(&exec_dir)), Some(&blame_argv), flags);
        if code != SUCCESS {
            return code;
        }
    }

    /* C makes two passes over the lines here to free the commits they share.  The lines
     * are normally gone at this point (the view was reset by begin_update()); only then
     * can the commit store be emptied. */
    if view.lines() == 0 {
        BLAME_COMMITS.get().clear();
    }

    string_copy_rev(&mut state.history_state.id, &env.ref_);
    state.history_state.filename = Some(get_path(&env.file));
    if state.history_state.filename.is_none() {
        return ERROR_OUT_OF_MEMORY;
    }
    {
        let file: &[u8] = cstr(&env.file);

        string_format!(view.vid, SIZEOF_REF, "%s", file);
        string_format!(view.ref_, SIZEOF_REF, "%s ...", file);
    }

    SUCCESS
}

fn get_blame_commit(_view: V, id: &[u8]) -> Option<usize> {
    /* C: strncmp(blame->commit->id, id, REPO_INFO_SIZEOF_REV - 1) against the commit of every line. */
    let id = cstr(id);
    let id = &id[..id.len().min(repo_sizeof_rev() - 1)];

    Some(BLAME_COMMITS.get().get(id) as usize)
}

fn read_blame_commit(view: V, text: &[u8], state: &mut BlameState) -> Option<usize> {
    if !parse_blame_header(&mut state.header, text) {
        return None;
    }

    get_blame_commit(view, text)
}

/// `blame_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn blame_read(view: V, buf: Option<&mut [u8]>, _force_stop: bool) -> bool {
    let mut view = view;
    let state = view.private::<BlameState>();

    let Some(buf) = buf else {
        if failed_to_load_initial_view(view) {
            die!("No blame exist for %s", &view.vid);
        }

        if view.env().goto_lineno > 0 {
            select_view_line(view, view.env().goto_lineno as usize);
            view.env().goto_lineno = 0;
        }

        let vid: BString = view.vid.clone();
        string_format!(view.ref_, SIZEOF_REF, "%s", &vid);
        if view_is_displayed(view) {
            update_view_title(view);
            redraw_view_from(view, 0);
        }
        return true;
    };
    let buf: &[u8] = buf;

    match state.commit {
        None => {
            state.commit = read_blame_commit(view, buf, state);
        }

        Some(commit) if buf.first() == Some(&b'\t') => {
            /* C: strncpy(blame->text, buf->data + 1, buf->size - 1) */
            let text = view.rows::<Blame>().add_text(cstr(&buf[1..]));
            let blame = Blame { commit: commit as u32, lineno: state.header.orig_lineno as u32, text };
            let Some(line) = add_line_alloc(view, blame, LINE_DEFAULT, false) else {
                return false;
            };

            view_column_info_update(view, line);

            state.commit = None;
        }

        Some(commit) => {
            let commit = &mut BLAME_COMMITS.get().commits[commit];

            if parse_blame_info(commit, &mut state.author, &mut state.committer, buf) {
                let Some(commit_filename) = commit.filename else {
                    return false;
                };

                match state.filename {
                    None => state.filename = Some(commit_filename),
                    Some(filename) => {
                        if strcmp(filename, commit_filename) != 0 {
                            state.auto_filename_display = true;
                            view.force_redraw = true;
                            blame_update_file_name_visibility(view);
                        }
                    }
                }
            }
        }
    }

    true
}

/// `blame_ops.get_column_data`: Extract the column data of a line.
fn blame_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    let blame: &'static Blame = view.row::<Blame>(line);
    let column = get_view_column(view, ViewColumnType::DATE);
    let use_author_date = column.is_some_and(|column| column.opt.date.use_author);

    if let Some(commit) = blame_commit(blame) {
        column_data.id = Some(commit.id.as_bytes());
        column_data.author = commit.author;
        column_data.committer = commit.committer;
        column_data.file_name = commit.filename;
        column_data.date = Some(if use_author_date { commit.author_time } else { commit.commit_time });
        column_data.commit_title = Some(commit.title.as_slice());
    }

    column_data.text = Some(detach(view.rows::<Blame>().text(blame.text)));

    true
}

#[cold]
#[inline(never)]
fn check_blame_commit(blame: &Blame, check_null_id: bool) -> bool {
    match blame_commit(blame) {
        None => report!("Commit data not loaded yet"),
        Some(commit) if check_null_id && string_rev_is_null(&commit.id) => {
            report!("No commit exist for the selected line");
        }
        Some(_) => return true,
    }
    false
}

fn setup_blame_parent_line(view: V, blame: &Blame) {
    let mut view = view;
    let mut from = BString::new();
    let mut to = BString::new();
    let mut io = Io::new();
    let mut parent_lineno: i32 = -1;
    let mut blamed_lineno: i32 = -1;
    let Some(commit) = blame_commit(blame) else {
        return;
    };

    {
        let env = view.env();

        if !string_format!(from, SIZEOF_REF + SIZEOF_STR, "%s:%s", &env.ref_, &env.file)
            || !string_format!(to, SIZEOF_REF + SIZEOF_STR, "%s:%s", &commit.id, commit.filename)
        {
            return;
        }
    }

    let diff_tree_argv = argv!["git", "diff", encoding_arg(), "--no-ext-diff", "--no-color", "-U0", &from, &to, "--"];

    if !io_run(&mut io, IO_RD, None, &[], &diff_tree_argv) {
        return;
    }

    let text: &[u8] = detach(view.rows::<Blame>().text(blame.text));

    while let Some(line) = io_get(&mut io, b'\n', true) {
        let line: &[u8] = cstr(line);
        let first = line.first().copied().unwrap_or(0);

        if first == b'@' {
            let pos = strchr(line, b'+');

            parent_lineno = atoi(line.get(4..).unwrap_or(b""));
            if let Some(pos) = pos {
                blamed_lineno = atoi(&line[pos + 1..]);
            }
        } else if first == b'+' && parent_lineno != -1 {
            if blame.lineno as u64 == blamed_lineno as i64 as u64 && strcmp(text, &line[1..]) == 0 {
                view.pos.lineno = if parent_lineno != 0 { (parent_lineno - 1) as i64 as usize } else { 0 };
                break;
            }
            blamed_lineno = blamed_lineno.wrapping_add(1);
        }
    }

    io_done(&mut io);
}

#[cold]
#[inline(never)]
fn blame_go_forward(view: V, blame: &Blame, parent: bool) {
    let state = view.private::<BlameState>();
    let history_state = &state.history_state;
    let Some(commit) = blame_commit(blame) else {
        return;
    };
    let id: Rev = if parent { commit.parent_id } else { commit.id };
    let filename: &'static [u8] = (if parent { commit.parent_filename } else { commit.filename }).unwrap_or(b"");

    if id.is_empty() && parent {
        /* Upstream issue #1315 (after upstream PR #1316): name the commit, so it is
         * clear that the command works on the commit blamed for the selected line. */
        report!("Commit %.8s (blamed for the selected line) has no parents with this file", &commit.id);
        return;
    }

    if strcmp(&history_state.id, &id) == 0 && strcmp(history_state.filename.unwrap_or(b""), filename) == 0 {
        report!("Commit %.8s is already being displayed", &id);
        return;
    }

    if push_view_history_state(BLAME_VIEW_HISTORY.get(), &view.pos, Some(history_state)).is_none() {
        report!("Failed to save current view state");
        return;
    }

    string_ncopy(&mut view.env().ref_, SIZEOF_STR, &id);
    string_ncopy(&mut view.env().file, SIZEOF_STR, filename);
    if parent {
        setup_blame_parent_line(view, blame);
        view.env().goto_lineno = view.pos.lineno as u64;
    } else {
        view.env().goto_lineno = (blame.lineno as u64).wrapping_sub(1);
    }
    reload_view(view);
}

#[cold]
#[inline(never)]
fn blame_go_back(view: V) {
    let mut view = view;
    let mut history_state = BlameHistoryState::default();

    if !pop_view_history_state(BLAME_VIEW_HISTORY.get(), Some(&mut view.pos), Some(&mut history_state)) {
        report!("Already at start of history");
        return;
    }

    string_ncopy(&mut view.env().ref_, SIZEOF_STR, &history_state.id);
    string_ncopy(&mut view.env().file, SIZEOF_STR, history_state.filename.unwrap_or(b""));
    view.env().goto_lineno = view.pos.lineno as u64;
    reload_view(view);
}

/// `blame_ops.request`: Handle a request for the selected line.
fn blame_request(view: V, request: Request, line: usize) -> Request {
    let flags = if view_is_displayed(view) { OPEN_SPLIT } else { OPEN_DEFAULT };
    /* Copied: reloading the view drops the rows. */
    let blame: Blame = *view.row::<Blame>(line);
    let mut diff = diff_view();
    let state = view.private::<BlameState>();
    let env = view.env();

    match request {
        REQ_VIEW_BLAME | REQ_PARENT => {
            if check_blame_commit(&blame, request == REQ_VIEW_BLAME) {
                blame_go_forward(view, &blame, request == REQ_PARENT);
            }
        }

        REQ_BACK => blame_go_back(view),

        REQ_ENTER => 'enter: {
            if !check_blame_commit(&blame, false) {
                break 'enter;
            }
            let Some(commit) = blame_commit(&blame) else {
                break 'enter;
            };
            let filename: &'static [u8] = commit.filename.unwrap_or(b"");

            if view_is_displayed(diff) && strcmp(&commit.id, &diff.ref_) == 0 {
                break 'enter;
            }

            if push_view_history_state(BLAME_VIEW_HISTORY.get(), &view.pos, Some(&state.history_state)).is_none() {
                report!("Failed to save current view state");
                break 'enter;
            }

            if string_rev_is_null(&commit.id) {
                if !commit.parent_id.is_empty() {
                    let diff_parent_argv =
                        GIT_DIFF_BLAME!(encoding_arg(), diff_context_arg(), diff_prefix_arg(), ignore_space_arg(), word_diff_arg(), filename);

                    open_argv(Some(view), diff, &diff_parent_argv, None, flags);
                } else {
                    let diff_no_parent_argv = GIT_DIFF_BLAME_NO_PARENT!(encoding_arg(), diff_context_arg(), ignore_space_arg(), filename);

                    open_argv(Some(view), diff, &diff_no_parent_argv, None, flags);
                }
                if diff.pipe {
                    string_copy_rev(&mut diff.ref_, null_id());
                }
            } else {
                string_ncopy(&mut env.file, SIZEOF_STR, filename);
                env.blame_lineno = blame.lineno as u64;
                open_diff_view(Some(view), flags | OPEN_RELOAD);
            }
        }

        REQ_VIEW_MAIN => {
            let commit: BString = env.commit.clone();

            string_copy_rev(&mut env.goto_id, &commit);
            if !opt().file_args.is_null() && opt().file_filter {
                opt().file_filter = false;
                update_status!(":set file-filter = no");
            }
            if !opt().rev_args.is_null() && opt().rev_filter {
                opt().rev_filter = false;
                update_status!(":set rev-filter = no");
            }
            open_main_view(Some(view), OPEN_RELOAD);
        }

        REQ_VIEW_BLOB => {
            if let Some(filename) = blame_commit(&blame).and_then(|commit| commit.filename) {
                string_ncopy(&mut env.file, SIZEOF_STR, filename);
            }
            return request;
        }

        _ => return request,
    }

    REQ_NONE
}

/// `blame_ops.select`: Select a line.
fn blame_select(view: V, line: usize) {
    let mut view = view;
    let blame: &'static Blame = view.row::<Blame>(line);
    let text: &'static [u8] = detach(view.rows::<Blame>().text(blame.text));
    let env = view.env();

    let Some(commit) = blame_commit(blame) else {
        return;
    };
    let filename: &'static [u8] = commit.filename.unwrap_or(b"");

    if string_rev_is_null(&commit.id) {
        env.commit.clear();
        string_ncopy(&mut view.ref_, SIZEOF_REF, filename);
    } else {
        string_copy_rev(&mut env.commit, &commit.id);
        string_format!(view.ref_, SIZEOF_REF, "%s:%s", &commit.id, filename);
    }

    if strcmp(filename, &env.file) != 0 {
        string_format!(env.file_old, SIZEOF_STR, "%s", filename);
    } else {
        env.file_old.clear();
    }

    env.lineno = view.pos.lineno as u64 + 1;
    string_ncopy(&mut env.text, SIZEOF_STR, text);
    env.blob.clear();
}

/// `blame_ops`
pub static BLAME_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::Commit,
    flags: ViewFlag(VIEW_SEND_CHILD_ENTER.0 | VIEW_BLAME_LIKE.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<BlameState>),
    open: blame_open,
    read: Some(blame_read),
    draw: crate::draw::view_column_draw,
    request: blame_request,
    grep: crate::view::view_column_grep,
    select: blame_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::FILE_NAME) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(blame_get_column_data),
};

/// `DEFINE_VIEW(blame)`: `struct view blame_view`.
pub static BLAME_VIEW: Global<View> = Global::new(View::new("blame", &BLAME_OPS));

/// `&blame_view`
#[inline]
pub fn blame_view() -> V {
    V::from_global(&BLAME_VIEW)
}

/// `open_blame_view(prev, flags)`
#[inline]
pub fn open_blame_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, blame_view(), flags);
}
