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

//! blob.c / blob.h — the blob view.

use crate::display::open_editor;
use crate::io::{default_encoding, get_path_encoding, io_run_buf};
use crate::keys::get_view_key;
use crate::line::LINE_DEFAULT;
use crate::options::opt;
use crate::pager::{pager_common_read, pager_request};
use crate::parse::get_path;
use crate::refdb::is_head_commit;
use crate::repo::repo;
use crate::request::{Request, REQ_EDIT, REQ_NONE, REQ_REFRESH, REQ_VIEW_BLAME, REQ_VIEW_TREE};
use crate::string::{cstr, string_concat_path, string_copy_rev, string_ncopy, string_rev_is_null, strrchr, BString};
use crate::tig::{SIZEOF_REF, SIZEOF_STR};
use crate::tree::open_blob_editor;
use crate::types::ViewColumnType;
use crate::ui::open_file_finder;
use crate::util::{Global, StatusCode};
use crate::view::*;
use crate::wrap::view_line_of;

/// `struct blob_state`: the blob view's private state.
#[derive(Debug, Default)]
pub struct BlobState {
    /// `char commit[SIZEOF_REF]`
    pub commit: BString,
    pub file: Option<BString>,
}

/// `blob_ops`
pub static BLOB_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::Blob,
    flags: ViewFlag(VIEW_NO_FLAGS.0 | VIEW_REFRESH.0),
    private_new: Some(new_private::<BlobState>),
    open: blob_open,
    read: Some(blob_read),
    draw: crate::draw::view_column_draw,
    request: blob_request,
    grep: crate::view::view_column_grep,
    select: blob_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(crate::pager::pager_get_column_data),
};

/// `DEFINE_VIEW(blob)`: `struct view blob_view`.
pub static BLOB_VIEW: Global<View> = Global::new(View::new("blob", &BLOB_OPS));

/// `&blob_view`
#[inline]
pub fn blob_view() -> V {
    V::from_global(&BLOB_VIEW)
}

/// C `open_blob_view(prev, flags)`.
pub fn open_blob_view(prev: Option<V>, flags: OpenFlags) {
    let mut flags = flags;
    let mut view = blob_view();
    let in_blob_view = prev == Some(view);

    /* C: `opt_file_args && !opt_file_args[1]`, i.e. exactly one file argument. */
    if view.env().file.is_empty() && opt().file_args.len() == 1 {
        let file_arg: BString = opt().file_args[0].clone();
        let ls_tree_argv = argv!["git", "ls-tree", "-d", "-z", &view.env().commit, &file_arg];
        let mut buf = BString::new();

        /* Check that opt_file_args[0] is not a directory */
        if !io_run_buf(&ls_tree_argv, &mut buf, SIZEOF_STR, None, false) {
            string_concat_path(&mut view.env().file, SIZEOF_STR, &repo().prefix, &file_arg);
        }
    }

    if !in_blob_view && (view.lines() != 0 || !view.env().blob.is_empty() || !view.env().file.is_empty()) {
        if view.env().goto_lineno > 0 {
            flags |= OPEN_RELOAD;
        }
        open_view(prev, view, flags);
    } else {
        let commit: BString = view.env().commit.clone();
        let file = open_file_finder(&commit);

        if let Some(file) = file {
            clear_position(&mut view.pos);
            string_ncopy(&mut view.env().file, SIZEOF_STR, &file);
            view.env().blob.clear();
            open_view(prev, view, OPEN_RELOAD);
        }
    }
}

/// `blob_ops.open`: Open and read in all view content.
fn blob_open(view: V, flags: OpenFlags) -> StatusCode {
    let mut view = view;
    let state = view.private::<BlobState>();
    let blob_argv = argv!["git", "cat-file", "blob", "%(blob)"];
    /* C: `argv = (flags & (OPEN_PREPARED | OPEN_REFRESH)) ? view->argv : blob_argv`. */
    let use_view_argv = flags.has(OPEN_PREPARED | OPEN_REFRESH);

    if use_view_argv {
        state.file = Some(get_path(&view.env().file).to_vec());
        state.commit.clear();
    } else {
        let status_argv = argv!["git", "status", "-s", &view.env().file];
        let mut buf = BString::new();

        if is_head_commit(&view.env().commit)
            && !view.env().file.is_empty()
            && (repo().is_inside_work_tree || !repo().worktree.is_empty())
            && !io_run_buf(&status_argv, &mut buf, SIZEOF_STR, None, false)
        {
            state.file = Some(get_path(&view.env().file).to_vec());
        }

        if !string_rev_is_null(&view.env().commit) {
            string_ncopy(&mut state.commit, SIZEOF_REF, &view.env().commit);
        } else {
            state.commit.clear();
        }

        if view.env().blob.is_empty() && !view.env().file.is_empty() {
            let commit: &[u8] = if !state.commit.is_empty() { &state.commit } else { b"HEAD" };
            let mut blob_spec = BString::new();

            if !string_format!(blob_spec, SIZEOF_STR, "%s:%s", commit, view.env().file) {
                return error!("Failed to resolve blob from file name");
            }

            let rev_parse_argv = argv!["git", "rev-parse", &blob_spec];

            if !io_run_buf(&rev_parse_argv, &mut view.env().blob, SIZEOF_STR, None, false) {
                return error!("Failed to resolve blob from file name");
            }
        }
    }

    if state.file.is_none() && view.env().blob.is_empty() {
        return error!("No file chosen, press %s to open tree view", get_view_key(view, REQ_VIEW_TREE));
    }

    view.encoding = get_path_encoding(&view.env().file, default_encoding());

    if !view.env().file.is_empty() {
        let file = &view.env().file;
        string_ncopy(&mut view.ref_, SIZEOF_REF, file);
    } else {
        let id = view.ops.id.get();
        string_copy_rev(&mut view.ref_, id);
    }

    if use_view_argv {
        /* `begin_update()` ignores its argv for prepared and refreshed views. */
        begin_update_prepared(view, flags)
    } else {
        begin_update(view, None, Some(&blob_argv), flags)
    }
}

/// `blob_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn blob_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    let Some(buf) = buf else {
        if view.env().goto_lineno > 0 {
            select_view_line(view, view_line_of(view, view.env().goto_lineno as usize + 1));
            view.env().goto_lineno = 0;
        }
        return true;
    };

    pager_common_read(view, Some(buf), LINE_DEFAULT, None)
}

/// `blob_ops.select`: Select a line.
fn blob_select(view: V, line: usize) {
    let state = view.private::<BlobState>();
    let text = box_text(view, line);

    if let Some(file) = &state.file {
        string_format!(view.env().file, SIZEOF_STR, "%s", file);
    }
    view.env().lineno = view.line[line].lineno() as u64;
    string_ncopy(&mut view.env().text, SIZEOF_STR, text);
}

/// glibc `__xpg_basename(filename)` (the `basename()` of `<libgen.h>`, which tig.h
/// includes): like C it cuts trailing slashes off `filename` in place.
fn basename(filename: &mut BString) -> BString {
    let len = cstr(filename).len();

    filename.truncate(len);
    if filename.is_empty() {
        return b".".to_vec();
    }

    match strrchr(filename, b'/') {
        /* There is no slash in the filename.  Return the whole string. */
        None => filename.clone(),
        Some(slash) if slash + 1 == filename.len() => {
            /* We must remove trailing '/'. */
            let mut p = slash;

            while p > 0 && filename[p - 1] == b'/' {
                p -= 1;
            }

            if p > 0 {
                /* p points past the last component: remove the trailing slashes. */
                filename.truncate(p);
                let start = filename.iter().rposition(|&c| c == b'/').map_or(0, |pos| pos + 1);
                filename[start..].to_vec()
            } else {
                /* The string only contains '/' characters. */
                b"/".to_vec()
            }
        }
        /* Go to the first character of the name. */
        Some(slash) => filename[slash + 1..].to_vec(),
    }
}

/// `blob_ops.request`: Handle a request for the selected line.
fn blob_request(view: V, request: Request, line: usize) -> Request {
    let mut view = view;
    let state = view.private::<BlobState>();

    match request {
        REQ_REFRESH => {
            match &state.file {
                None => report!("Cannot reload immutable blob"),
                Some(file) => {
                    string_ncopy(&mut view.env().file, SIZEOF_STR, file);
                    refresh_view(view);
                }
            }
            REQ_NONE
        }

        REQ_VIEW_BLAME => {
            string_ncopy(&mut view.env().ref_, SIZEOF_STR, &state.commit);
            view.env().goto_lineno = view.line[line].lineno() as u64 - 1;
            request
        }

        REQ_EDIT => {
            match &state.file {
                Some(file) => open_editor(file, view.line[line].lineno()),
                None => {
                    let name = basename(&mut view.ref_);
                    open_blob_editor(&view.vid, Some(&name), view.line[line].lineno());
                }
            }
            REQ_NONE
        }

        _ => pager_request(view, request, line),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xpg_basename() {
        let cases: [(&str, &str, &str); 10] = [
            ("", ".", ""),
            ("file.c", "file.c", "file.c"),
            ("src/file.c", "file.c", "src/file.c"),
            ("/abs/path/file", "file", "/abs/path/file"),
            ("dir/", "dir", "dir"),
            ("a/dir///", "dir", "a/dir"),
            ("/", "/", "/"),
            ("///", "/", "///"),
            ("/usr/", "usr", "/usr"),
            ("a//b", "b", "a//b"),
        ];

        for (input, expected, after) in cases {
            let mut filename = input.as_bytes().to_vec();
            assert_eq!(bstr::BStr::new(&basename(&mut filename)), expected, "basename({:?})", input);
            assert_eq!(bstr::BStr::new(&filename), after, "after basename({:?})", input);
        }
    }
}
