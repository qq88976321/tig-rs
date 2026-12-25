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

//! tree.c / tree.h — the tree view.

use crate::blob::open_blob_view;
use crate::display::{open_editor, view_is_displayed};
use crate::draw::view_column_draw;
use crate::io::{encoding_arg, get_temp_dir, io_kill, io_run_append};
use crate::line::{get_line_type, LineType, LINE_AUTHOR, LINE_COMMIT, LINE_COMMITTER, LINE_DEFAULT, LINE_DIRECTORY, LINE_FILE, LINE_HEADER};
use crate::options::{opt, recurse_tree_arg};
use crate::parse::{parse_author_line, parse_size};
use crate::refdb::is_head_commit;
use crate::repo::repo;
use crate::request::*;
use crate::string::{
    cstr, strchr, strcmp, string_copy_rev, string_copy_rev_from_commit_line, string_ncopy, string_rev_is_null, strncmp, strrchr,
    BString, Rev,
};
use crate::tig::{SIZEOF_REF, SIZEOF_STR};
use crate::types::ViewColumnType;
use crate::util::{detach, Global, Ident, StatusCode, Time, SUCCESS};
use crate::view::*;

/// The top of the path stack.  The state data is the length of the directory path before
/// the entry was pushed (C: `char *` pointing into `view->env->directory`).
static TREE_VIEW_HISTORY: Global<ViewHistory<usize>> = Global::new(ViewHistory::new());

fn pop_tree_stack_entry(view: V, position: Option<&mut Position>) {
    let mut path_position: usize = 0;

    /* C dereferences a NULL pointer when the stack is empty. */
    if pop_view_history_state(TREE_VIEW_HISTORY.get(), position, Some(&mut path_position)) {
        view.env().directory.truncate(path_position);
    }
}

fn push_tree_stack_entry(view: V, name: &[u8], position: &mut Position) {
    let env = view.env();
    let mut pathlen = cstr(&env.directory).len();
    let path_position = pathlen;

    if push_view_history_state(TREE_VIEW_HISTORY.get(), position, Some(&path_position)).is_none() {
        return;
    }

    if !string_format_from!(env.directory, SIZEOF_STR, &mut pathlen, "%s/", name) {
        pop_tree_stack_entry(view, None);
        return;
    }

    clear_position(position);
}

/* Parse output from git-ls-tree(1):
 *
 * 100644 blob 95925677ca47beb0b8cce7c0e0011bcc3f61470f  213045	tig.c
 */

/// `tree_path_is_parent(path)`
#[inline]
fn tree_path_is_parent(path: &[u8]) -> bool {
    strcmp(b"..", path) == 0
}

/// `struct tree_entry`: the row type of the tree view.  The name lives in the row store's
/// text arena.
#[derive(Clone, Copy)]
struct TreeEntry {
    id: Rev,
    commit: Rev,
    mode: libc::mode_t,
    /// Date from the author ident.
    author_time: Time,
    /// Author of the commit.
    author: Option<&'static Ident>,
    /// Date from the committer ident.
    commit_time: Time,
    /// Committer.
    committer: Option<&'static Ident>,
    size: u64,
    name: TextRef,
}

/// `struct tree_state`: the tree view's private state.
#[derive(Debug, Default)]
pub struct TreeState {
    /// `char commit[SIZEOF_REV]`
    pub commit: Rev,
    pub author: Option<&'static Ident>,
    pub author_time: Time,
    pub committer: Option<&'static Ident>,
    pub commit_time: Time,
    pub read_date: bool,

    /* Not in C: bookkeeping for doing the two linear searches of tree_read() and
     * tree_read_date() in less than linear time whenever that provably gives the same
     * result. */
    /// The entries are no longer known to be ordered by `tree_compare_entry()`.
    unsorted: bool,
    /// `view.sort` when the first entry was read (the user re-sorting the view while it
    /// loads changes it).
    sort_seen: bool,
    sort_current: usize,
    sort_reverse: bool,
    /// Entry name -> `[row, line index hint]` for `tree_read_date()`.
    index: Vec<[u32; 2]>,
    index_built: bool,
    /// Entries with the same name exist: use the C search.
    index_linear: bool,
    /// Number of entries that have an author.
    authored: usize,
}

const INDEX_EMPTY: u32 = u32::MAX;

#[inline]
fn tree_index_hash(name: &[u8]) -> usize {
    /* FNV-1a */
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

    for &c in name {
        hash = (hash ^ c as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash ^ (hash >> 32)) as usize
}

fn tree_index_build(view: V, state: &mut TreeState) {
    let rows = view.rows::<TreeEntry>();
    let size = (view.lines() * 2).next_power_of_two().max(16);
    let mask = size - 1;

    state.index_built = true;
    state.index_linear = rows.len() != view.lines();
    state.authored = 0;
    state.index.clear();
    state.index.resize(size, [INDEX_EMPTY, 0]);

    for (lineno, line) in view.line.iter().enumerate() {
        if !line.has_data() || line.data as usize >= rows.len() {
            state.index_linear = true;
            return;
        }

        let entry = &rows[line.data];
        let name = rows.text(entry.name);
        let mut slot = tree_index_hash(name) & mask;

        if entry.author.is_some() {
            state.authored += 1;
        }

        loop {
            let [row, _] = state.index[slot];

            if row == INDEX_EMPTY {
                break;
            }
            if rows.text(rows[row].name) == name {
                state.index_linear = true;
                return;
            }
            slot = (slot + 1) & mask;
        }
        state.index[slot] = [line.data, lineno as u32];
    }
}

fn tree_index_lookup(view: V, state: &TreeState, name: &[u8]) -> Option<[u32; 2]> {
    let rows = view.rows::<TreeEntry>();
    let mask = state.index.len() - 1;
    let mut slot = tree_index_hash(name) & mask;

    loop {
        let found = state.index[slot];

        if found[0] == INDEX_EMPTY {
            return None;
        }
        if rows.text(rows[found[0]].name) == name {
            return Some(found);
        }
        slot = (slot + 1) & mask;
    }
}

#[inline]
fn tree_path(view: V, line: usize) -> &'static [u8] {
    let rows = view.rows::<TreeEntry>();

    detach(rows.text(rows[view.line[line].data].name))
}

#[inline]
fn tree_compare_entry(view: V, line1: usize, line2: usize) -> i32 {
    if view.line[line1].type_ != view.line[line2].type_ {
        return if view.line[line1].type_ == LINE_DIRECTORY { -1 } else { 1 };
    }
    strcmp(tree_path(view, line1), tree_path(view, line2))
}

/// `tree_ops.get_column_data`: Extract the column data of a line.
fn tree_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    let type_ = view.line[line].type_;
    let entry: &'static TreeEntry = view.row::<TreeEntry>(line);
    let column = get_view_column(view, ViewColumnType::DATE);
    let use_author_date = column.is_some_and(|column| column.opt.date.use_author);

    if type_ == LINE_HEADER {
        return false;
    }

    column_data.author = entry.author;
    column_data.committer = entry.committer;
    column_data.date = Some(if use_author_date { entry.author_time } else { entry.commit_time });
    if type_ != LINE_DIRECTORY {
        column_data.file_size = Some(entry.size);
    }
    column_data.id = Some(entry.commit.as_bytes());
    column_data.mode = Some(entry.mode);
    column_data.file_name = Some(detach(view.rows::<TreeEntry>().text(entry.name)));

    true
}

/// `strtoul(mode, NULL, 8)`
fn parse_mode(mode: &[u8]) -> libc::mode_t {
    let mut pos = 0;
    let mut negative = false;
    let mut value: u64 = 0;

    while pos < mode.len() && matches!(mode[pos], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        pos += 1;
    }
    if pos < mode.len() && (mode[pos] == b'+' || mode[pos] == b'-') {
        negative = mode[pos] == b'-';
        pos += 1;
    }
    while pos < mode.len() && (b'0'..=b'7').contains(&mode[pos]) {
        value = value.wrapping_mul(8).wrapping_add((mode[pos] - b'0') as u64);
        pos += 1;
    }
    if negative {
        value = value.wrapping_neg();
    }

    value as libc::mode_t
}

fn tree_entry(view: V, type_: LineType, path: &[u8], mode: Option<&[u8]>, id: Option<&[u8]>, size: u64) -> Option<usize> {
    let path = cstr(path);
    let custom = type_ == LINE_HEADER || tree_path_is_parent(path);
    let mut entry = TreeEntry {
        id: Rev::new(),
        commit: Rev::new(),
        mode: 0,
        author_time: Time::default(),
        author: None,
        commit_time: Time::default(),
        committer: None,
        size,
        name: view.rows::<TreeEntry>().add_text(path),
    };

    if let Some(mode) = mode {
        entry.mode = parse_mode(mode);
    }
    if let Some(id) = id {
        string_copy_rev(&mut entry.id, id);
    }

    add_line_alloc(view, entry, type_, custom)
}

/// The search of `tree_read_date()` for the entry that a changed path annotates, and
/// killing the log once all entries are annotated.
fn tree_annotate_entry(view: V, state: &mut TreeState, text: &[u8]) {
    let mut view = view;
    let rows = view.rows::<TreeEntry>();
    let mut found: Option<usize> = None;
    let annotated: usize;

    if !state.index_built {
        tree_index_build(view, state);
    }

    if state.index_linear {
        /* The loop from C. */
        let mut count = 1;

        for i in 1..view.lines() {
            let entry = &rows[view.line[i].data];

            count += entry.author.is_some() as usize;
            if entry.author.is_some() || strcmp(rows.text(entry.name), text) != 0 {
                continue;
            }

            found = Some(i);
            break;
        }
        annotated = count;
    } else {
        /* Names are unique, so the only candidate is the entry with that name.  C never
         * looks at the first line of the view. */
        if let Some([row, hint]) = tree_index_lookup(view, state, text) {
            if rows[row].author.is_none() {
                let line = if view.line.get(hint as usize).is_some_and(|line| line.data == row) {
                    Some(hint as usize)
                } else {
                    view.line.iter().position(|line| line.data == row)
                };

                found = line.filter(|&line| line != 0);
            }
        }

        let first_authored = view.line.first().is_some_and(|line| rows[line.data].author.is_some());

        /* Only meaningful when nothing was found: all lines but the first were checked. */
        annotated = 1 + state.authored - first_authored as usize;
    }

    if let Some(i) = found {
        let entry = &mut rows[view.line[i].data];

        string_copy_rev(&mut entry.commit, &state.commit);
        entry.author = state.author;
        entry.author_time = state.author_time;
        entry.committer = state.committer;
        entry.commit_time = state.commit_time;
        state.authored += entry.author.is_some() as usize;
        view.line[i].set_dirty(true);
        view_column_info_update(view, i);
        return;
    }

    if annotated == view.lines() {
        io_kill(&mut view.io);
    }
}

fn tree_read_date(view: V, buf: Option<&mut [u8]>, state: &mut TreeState) -> bool {
    let env = view.env();

    let Some(buf) = buf else {
        if state.read_date {
            state.read_date = false;
            return true;
        }

        /* Find next entry to process */
        if view.lines() == 0 {
            let directory: BString = env.directory.clone();
            let ref_: BString = view.ref_.clone();

            tree_entry(view, LINE_HEADER, &directory, None, None, 0);
            tree_entry(view, LINE_DIRECTORY, b"..", Some(b"040000"), Some(&ref_), 0);
            report!("Tree is empty");
            return true;
        }

        let id: BString = view.ops.id.get().to_vec();
        let exec_dir: BString = repo().exec_dir.clone();
        let log_file = argv!["git", "log", encoding_arg(), "--no-color", "--pretty=raw", "--cc", "--raw", &id, "--", "%(directory)"];

        if begin_update(view, Some(cstr(&exec_dir)), Some(&log_file), OPEN_EXTRA) != SUCCESS {
            report!("Failed to load tree data");
            return true;
        }

        state.read_date = true;
        return false;
    };

    /* Most lines of the log (messages, tree, parent ...) are of no interest: look at the
     * first byte before anything else, like C does. */
    let first = buf.first().copied().unwrap_or(0);

    if first != b'c' && first != b'a' && first != b':' {
        return true;
    }

    let text: &[u8] = cstr(buf);

    if first == b'c' {
        /* C: `get_line_type(text) == LINE_COMMIT`, else (two branches further down)
         * `get_line_type(text) == LINE_COMMITTER`. */
        let type_ = get_line_type(text);

        if type_ == LINE_COMMIT {
            string_copy_rev_from_commit_line(&mut state.commit, text);
        } else if type_ == LINE_COMMITTER {
            parse_author_line(text.get("committer ".len()..).unwrap_or(b""), Some(&mut state.committer), Some(&mut state.commit_time));
        }
    } else if first == b'a' {
        if get_line_type(text) == LINE_AUTHOR {
            parse_author_line(text.get("author ".len()..).unwrap_or(b""), Some(&mut state.author), Some(&mut state.author_time));
        }
    } else if first == b':' {
        let Some(pos) = strrchr(text, b'\t') else {
            return true;
        };
        let mut text = &text[pos + 1..];
        let directory = cstr(&env.directory);

        if !directory.is_empty() && strncmp(text, directory, directory.len()) == 0 {
            text = &text[directory.len()..];
        }
        if !opt().recurse_tree {
            if let Some(pos) = strchr(text, b'/') {
                text = &text[..pos];
            }
        }

        tree_annotate_entry(view, state, text);
    }

    true
}

/// `tree_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn tree_read(view: V, buf: Option<&mut [u8]>, _force_stop: bool) -> bool {
    let mut view = view;
    let state = view.private::<TreeState>();
    /* Note, type computed here is only used for sorting, not for drawing. */
    let mut type_ = LINE_DEFAULT;

    let buf = match buf {
        Some(buf) if !state.read_date => buf,
        buf => return tree_read_date(view, buf, state),
    };

    if view.lines() == 0 {
        let directory: BString = view.env().directory.clone();

        if tree_entry(view, LINE_HEADER, &directory, None, None, 0).is_none() {
            return false;
        }
    }

    /* 100644 */
    let data: &[u8] = cstr(buf);
    let mode = data;

    /* blob */
    let Some(pos) = strchr(data, b' ') else {
        return false;
    };
    let pos = pos + 1;
    if strncmp(&data[pos..], b"blob", "blob".len()) == 0 {
        type_ = LINE_FILE;
    } else if strncmp(&data[pos..], b"tree", "tree".len()) == 0 {
        type_ = LINE_DIRECTORY;
    }

    /* 95925677ca47beb0b8cce7c0e0011bcc3f61470f */
    let Some(id) = strchr(&data[pos..], b' ') else {
        return false;
    };
    let id = pos + id + 1;

    /* 213045 */
    let Some(pos) = strchr(&data[id..], b' ') else {
        return false;
    };
    let pos = id + pos + 1;
    let size = parse_size(&data[pos..]);

    /* tig.c */
    let Some(path) = strchr(&data[pos..], b'\t') else {
        return false;
    };
    let mut path = &data[pos + path + 1..];

    /* Strip the path part ... */
    let has_directory = {
        let directory = cstr(&view.env().directory);
        let striplen = directory.len();

        if striplen != 0 && path.len() > striplen {
            path = &path[striplen..];
        }
        striplen != 0
    };

    if has_directory {
        /* Insert "link" to parent directory. */
        if view.lines() == 1 {
            let ref_: BString = view.ref_.clone();

            if tree_entry(view, LINE_DIRECTORY, b"..", Some(b"040000"), Some(&ref_), 0).is_none() {
                return false;
            }
        }
    }

    let Some(entry) = tree_entry(view, type_, path, Some(mode), Some(&data[id..]), size as u64) else {
        return false;
    };
    let data = view.line[entry].data;
    view_column_info_update(view, entry);

    /* Skip "Directory ..." and ".." line. */
    let start = 1 + has_directory as usize;

    /* The entries are kept ordered by tree_compare_entry(), which for files and
     * directories is a proper ordering: unless something else rearranged the lines (the
     * user changing the sort order while the view loads) the first line that sorts after
     * the new entry can be found with a binary search instead of the linear one of C. */
    {
        let sort_current = view.sort.current as usize;
        let sort_reverse = view.sort.reverse;

        if !state.sort_seen {
            state.sort_seen = true;
            state.sort_current = sort_current;
            state.sort_reverse = sort_reverse;
        } else if state.sort_current != sort_current || state.sort_reverse != sort_reverse {
            state.unsorted = true;
        }
        if type_ != LINE_FILE && type_ != LINE_DIRECTORY {
            state.unsorted = true;
        }
    }

    let found = if start >= entry {
        None
    } else if state.unsorted {
        (start..entry).find(|&line| tree_compare_entry(view, line, entry) > 0)
    } else if tree_compare_entry(view, entry - 1, entry) <= 0 {
        None
    } else {
        let mut low = start;
        let mut high = entry - 1;

        /* line[high] sorts after the entry; find the first such line. */
        while low < high {
            let middle = low + (high - low) / 2;

            if tree_compare_entry(view, middle, entry) <= 0 {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        Some(low)
    };

    if let Some(line) = found {
        view.line.copy_within(line..entry, line + 1);

        view.line[line].data = data;
        view.line[line].type_ = type_;
        view.line[line].set_dirty(true);
        view.line[line].set_cleareol(true);
        for moved in &mut view.line[line + 1..=entry] {
            moved.set_dirty(true);
            moved.set_cleareol(true);
            moved.set_lineno(moved.lineno().wrapping_add(1));
        }
        return true;
    }

    /* Move the current line to the first tree entry. */
    if !check_position(&view.prev_pos) && !check_position(&view.pos) {
        goto_view_line(view, 0, 1);
    }

    true
}

/// `tree_ops.draw`: Draw one line.
fn tree_draw(view: V, line: usize, lineno: u32) -> bool {
    let type_ = view.line[line].type_;

    if type_ == LINE_HEADER {
        draw_formatted!(view, type_, "Directory path /%s", tree_path(view, line));
        return true;
    }

    view_column_draw(view, line, lineno)
}

/// C `open_blob_editor(id, name, lineno)`; `name` `None` is C `NULL`.
pub fn open_blob_editor(id: &[u8], name: Option<&[u8]>, lineno: u32) {
    let id = cstr(id);
    let blob_argv = argv!["git", "cat-file", "blob", id];
    let mut file = BString::new();
    let name = cstr(name.unwrap_or(b"unknown"));

    if !string_format!(file, SIZEOF_STR, "%s/tigblob.XXXXXX.%s", get_temp_dir(), name) {
        report!("Temporary file name is too long");
        return;
    }

    file.push(0);
    let fd = unsafe { libc::mkstemps(file.as_mut_ptr() as *mut libc::c_char, name.len() as libc::c_int + 1) };
    file.pop();

    if fd == -1 {
        report!("Failed to create temporary file");
    } else if !io_run_append(&blob_argv, fd) {
        report!("Failed to save blob data to file");
    } else {
        open_editor(&file, lineno);
    }
    if fd != -1 {
        file.push(0);
        unsafe { libc::unlink(file.as_ptr() as *const libc::c_char) };
    }
}

/// `tree_ops.request`: Handle a request for the selected line.
fn tree_request(view: V, request: Request, line: usize) -> Request {
    let mut view = view;
    let type_ = view.line[line].type_;
    let entry: TreeEntry = *view.row::<TreeEntry>(line);
    let name: &'static [u8] = tree_path(view, line);
    let env = view.env();

    match request {
        REQ_VIEW_BLAME => {
            if type_ != LINE_FILE {
                report!("Blame only supported for files");
                return REQ_NONE;
            }

            string_ncopy(&mut env.ref_, SIZEOF_STR, &view.vid[..view.vid.len().min(SIZEOF_REF)]);
            return request;
        }

        REQ_EDIT => {
            if type_ != LINE_FILE {
                report!("Edit only supported for files");
            } else if !is_head_commit(&view.vid) {
                open_blob_editor(&entry.id, Some(name), 0);
            } else {
                let file: BString = env.file.clone();

                open_editor(&file, 0);
            }
            return REQ_NONE;
        }

        REQ_PARENT | REQ_BACK => {
            if env.directory.is_empty() {
                /* quit view if at top of tree */
                return REQ_VIEW_CLOSE;
            }
            /* fake 'cd  ..' */
            let mut position = view.pos;
            pop_tree_stack_entry(view, Some(&mut position));
            view.pos = position;
            reload_view(view);
            return REQ_NONE;
        }

        REQ_ENTER => {}

        _ => return request,
    }

    /* Cleanup the stack if the tree view is at a different tree. */
    if env.directory.is_empty() {
        reset_view_history(TREE_VIEW_HISTORY.get());
    }

    match type_ {
        LINE_DIRECTORY => {
            /* Depending on whether it is a subdirectory or parent link
             * mangle the path buffer. */
            let mut position = view.pos;

            if tree_path_is_parent(name) && !env.directory.is_empty() {
                pop_tree_stack_entry(view, Some(&mut position));
            } else {
                let basename = name;

                push_tree_stack_entry(view, basename, &mut position);
            }
            view.pos = position;

            /* Trees and subtrees share the same ID, so they are not not
             * unique like blobs. */
            reload_view(view);
        }

        LINE_FILE => {
            let flags = if view_is_displayed(view) { OPEN_SPLIT } else { OPEN_DEFAULT };

            open_blob_view(Some(view), flags);
        }

        _ => return REQ_NONE,
    }

    REQ_NONE
}

/// `tree_ops.select`: Select a line.
fn tree_select(view: V, line: usize) {
    let mut view = view;
    let type_ = view.line[line].type_;
    let entry: &'static TreeEntry = view.row::<TreeEntry>(line);
    let name: &'static [u8] = tree_path(view, line);
    let env = view.env();

    if type_ == LINE_HEADER {
        string_format!(view.ref_, SIZEOF_REF, "Files in /%s", &env.directory);
        return;
    }

    if type_ == LINE_DIRECTORY && tree_path_is_parent(name) {
        string_ncopy(&mut view.ref_, SIZEOF_REF, b"Open parent directory");
        env.blob.clear();
        return;
    }

    if type_ == LINE_FILE {
        let directory: BString = env.directory.clone();

        string_copy_rev(&mut env.blob, &entry.id);
        string_format!(env.file, SIZEOF_STR, "%s%s", &directory, name);
    }

    string_copy_rev(&mut view.ref_, &entry.id);
}

/// `tree_ops.open`: Open and read in all view content.
fn tree_open(view: V, flags: OpenFlags) -> StatusCode {
    let mut view = view;
    let env = view.env();
    let tree_argv = argv!["git", "ls-tree", recurse_tree_arg(), "-l", "%(commit)", "--", "%(directory)"];

    if string_rev_is_null(&env.commit) {
        return error!("No tree exists for this commit");
    }

    let prefix: BString = cstr(&repo().prefix).to_vec();

    if view.lines() == 0 && !prefix.is_empty() {
        let mut pos = 0;

        while pos < prefix.len() {
            let end = strchr(&prefix[pos..], b'/').map(|end| pos + end);
            let mut position = view.pos;

            push_tree_stack_entry(view, &prefix[pos..end.unwrap_or(prefix.len())], &mut position);
            view.pos = position;
            match end {
                Some(end) => pos = end + 1,
                None => break,
            }
        }
    } else if strcmp(&view.vid, view.ops.id.get()) != 0 {
        env.directory.clear();
    }

    let exec_dir: BString = repo().exec_dir.clone();

    begin_update(view, Some(cstr(&exec_dir)), Some(&tree_argv), flags)
}

/// `tree_ops`
pub static TREE_OPS: ViewOps = ViewOps {
    type_: "file",
    id: OpsId::Commit,
    flags: ViewFlag(VIEW_SEND_CHILD_ENTER.0 | VIEW_SORTABLE.0 | VIEW_TREE_LIKE.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<TreeState>),
    open: tree_open,
    read: Some(tree_read),
    draw: tree_draw,
    request: tree_request,
    grep: crate::view::view_column_grep,
    select: tree_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::FILE_NAME) | view_column_bit(ViewColumnType::FILE_SIZE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::MODE),
    get_column_data: Some(tree_get_column_data),
};

/// `DEFINE_VIEW(tree)`: `struct view tree_view`.
pub static TREE_VIEW: Global<View> = Global::new(View::new("tree", &TREE_OPS));

/// `&tree_view`
#[inline]
pub fn tree_view() -> V {
    V::from_global(&TREE_VIEW)
}

/// `open_tree_view(prev, flags)`
#[inline]
pub fn open_tree_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, tree_view(), flags);
}
