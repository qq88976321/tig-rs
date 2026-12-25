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

//! refs.c / refs.h — the refs view.

use crate::argv::{argv_format, Argv};
use crate::display::view_is_displayed;
use crate::io::{encoding_arg, io_memchr};
use crate::line::LINE_DEFAULT;
use crate::main_view::{main_view, open_main_view};
use crate::options::{commit_order_arg, log_custom_pretty_arg, opt, opt_cmdline_args, show_notes_arg};
use crate::parse::parse_author_line;
use crate::refdb::{foreach_ref, get_ref_format, load_refs, ref_update_env, Ref};
use crate::request::{Request, REQ_ENTER, REQ_NONE, REQ_REFRESH};
use crate::string::{cstr, strcmp, string_copy_rev, string_expand, string_ncopy, strncmp, BString, Rev};
use crate::tig::{SIZEOF_REF, SIZEOF_STR};
use crate::types::{ReferenceType, ViewColumnType};
use crate::util::{Global, Ident, StatusCode, Time, SUCCESS};
use crate::view::*;
use crate::watch::{watch_register, WATCH_HEAD, WATCH_REFS};

/*
 * Branch backend
 */

/// `struct reference`: the row type of the refs view.
#[derive(Clone, Copy)]
struct Reference {
    /// Author of the last commit.
    author: Option<&'static Ident>,
    /// Date of the last activity.
    author_time: Time,
    /// Last committer.
    committer: Option<&'static Ident>,
    /// Date of the last activity.
    commit_time: Time,
    /// First line of the commit message (C: `char title[128]`): text in the row store arena.
    title: TextRef,
    /// Name and commit ID information.
    ref_: &'static Ref,
}

/// `static const struct ref *refs_all`
static REFS_ALL: Global<Option<&'static Ref>> = Global::new(None);
/// The column list the default sort column was last chosen for (upstream issue #408).
static REFS_SORT_COLUMNS: Global<usize> = Global::new(0);
const REFS_ALL_NAME: &str = "All references";
const REFS_TAGS_NAME: &str = "All tags";
const REFS_BRANCHES_NAME: &str = "All branches";
const REFS_REMOTES_NAME: &str = "All remotes";

/// `ref == refs_all`
#[inline]
fn ref_is_all(ref_: &Ref) -> bool {
    REFS_ALL.get().is_some_and(|all| std::ptr::eq(all, ref_))
}

/// `refs_is_all(reference)`
#[inline]
fn refs_is_all(reference: &Reference) -> bool {
    ref_is_all(reference.ref_)
}

/// `enum refs_filter`
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum RefsFilter {
    REFS_FILTER_NONE = 0,
    REFS_FILTER_TAGS = 1 << 0,
    REFS_FILTER_BRANCHES = 1 << 1,
    REFS_FILTER_REMOTES = 1 << 2,
    REFS_FILTER_ALL = 1 << 3,
}
use RefsFilter::*;

/// `enum refs_filter refs_filter`
static REFS_FILTER: Global<RefsFilter> = Global::new(REFS_FILTER_NONE);

/// `refs_ops.get_column_data`: Extract the column data of a line.
fn refs_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    let reference: &'static Reference = view.row::<Reference>(line);
    let column = get_view_column(view, ViewColumnType::DATE);
    let use_author_date = column.is_some_and(|column| column.opt.date.use_author);

    column_data.author = reference.author;
    column_data.committer = reference.committer;
    column_data.date = Some(if use_author_date { reference.author_time } else { reference.commit_time });
    column_data.id = Some(reference.ref_.id.as_bytes());
    column_data.ref_ = Some(reference.ref_);
    column_data.commit_title = Some(view.rows::<Reference>().text(reference.title));

    true
}

/// `refs_ops.request`: Handle a request for the selected line.
fn refs_request(view: V, request: Request, line: usize) -> Request {
    match request {
        REQ_REFRESH => {
            load_refs(true);
            refresh_view(view);
            REQ_NONE
        }

        REQ_ENTER => {
            let reference = *view.row::<Reference>(line);
            let ref_ = reference.ref_;
            let all_references_argv = GIT_MAIN_LOG!(
                encoding_arg(),
                commit_order_arg(),
                "%(mainargs)",
                "",
                if refs_is_all(&reference) { "--all".as_bytes() } else { ref_.id.as_bytes() },
                "",
                show_notes_arg(),
                log_custom_pretty_arg()
            );
            let flags = if view_is_displayed(view) { OPEN_SPLIT } else { OPEN_DEFAULT };
            let mut main = main_view();

            if !argv_format(main.env(), &mut main.argv, &all_references_argv, 0) {
                report!("Failed to format argument");
            } else {
                open_main_view(Some(view), flags | OPEN_PREPARED);
            }
            REQ_NONE
        }

        _ => request,
    }
}

/// `refs_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn refs_read(view: V, buf: Option<&mut [u8]>, force_stop: bool) -> bool {
    /* Scratch buffer for the expanded title (C: expands into each `reference->title`). */
    static TITLE: Global<BString> = Global::new(Vec::new());
    let mut view = view;
    let mut template_author: Option<&'static Ident> = None;
    let mut template_author_time = Time::default();
    let mut template_committer: Option<&'static Ident> = None;
    let mut template_commit_time = Time::default();

    let Some(buf) = buf else {
        /* Upstream issue #408: `refs_open()` sorts before the commit data arrives, so a
         * sort column chosen by the user that depends on it (date, author, title, ...)
         * needs another pass once everything is loaded.  Never needed for the default. */
        if !force_stop && !view.sort.current.is_null() && get_sort_field(view) != ViewColumnType::REF {
            /* Line numbers take part in the ordering of otherwise equal rows: number the
             * rows in the default order first, exactly as on a first load followed by
             * `:toggle sort-field` / `:toggle sort-order`. */
            if let Some(column) = get_view_column(view, ViewColumnType::REF) {
                let sort = view.sort;

                view.sort.current = column;
                view.sort.reverse = false;
                resort_view(view, true);
                view.sort = sort;
            }
            resort_view(view, false);
            if view.pos.lineno < view.lines() {
                refs_select(view, view.pos.lineno);
            }
            if !view.win.is_null() {
                crate::draw::redraw_view(view);
            }
        }
        return true;
    };
    let buf: &[u8] = buf;

    if buf.first().copied().unwrap_or(0) == 0 {
        return false;
    }

    let id = cstr(buf);
    let author = io_memchr(buf, Some(0), 0);
    let committer = io_memchr(buf, author, 0);
    let title = io_memchr(buf, committer, 0);

    if let Some(author) = author {
        parse_author_line(cstr(&buf[author..]), Some(&mut template_author), Some(&mut template_author_time));
    }

    if let Some(committer) = committer {
        parse_author_line(cstr(&buf[committer..]), Some(&mut template_committer), Some(&mut template_commit_time));
    }

    /* The expanded title is the same for every reference of the commit: store it once. */
    let mut title_ref: Option<TextRef> = None;

    let rows = view.rows::<Reference>();
    let id_prefix: Option<[u8; 8]> = id.get(..8).and_then(|prefix| prefix.try_into().ok());

    for i in 0..view.lines() {
        let row = view.line[i].data;

        /* Every output line is matched against every reference: reject on the first
         * eight bytes before comparing the ids in full. */
        let ref_id = rows[row].ref_.id.as_bytes();
        if let Some(prefix) = id_prefix {
            if ref_id.len() < 8 || ref_id[..8] != prefix {
                continue;
            }
        }
        if ref_id != id {
            continue;
        }

        if let Some(title) = title {
            if title_ref.is_none() {
                let expanded = TITLE.get();

                string_expand(expanded, 128, cstr(&buf[title..]), 1);
                title_ref = Some(rows.add_text(expanded));
            }
        }

        let reference = &mut rows[row];

        reference.author = template_author;
        reference.author_time = template_author_time;
        reference.committer = template_committer;
        reference.commit_time = template_commit_time;

        if let Some(title_ref) = title_ref {
            reference.title = title_ref;
        }

        view.line[i].set_dirty(true);
        view_column_info_update(view, i);
    }

    true
}

fn refs_open_visitor(view: V, ref_: &'static Ref) -> bool {
    let is_all = ref_is_all(ref_);
    let fmt = get_ref_format(&opt().reference_format, ref_);

    if !is_all {
        match *REFS_FILTER.get() {
            REFS_FILTER_TAGS => {
                if ref_.type_ != ReferenceType::TAG && ref_.type_ != ReferenceType::LOCAL_TAG {
                    return true;
                }
            }
            REFS_FILTER_BRANCHES => {
                if ref_.type_ != ReferenceType::BRANCH && ref_.type_ != ReferenceType::HEAD {
                    return true;
                }
            }
            REFS_FILTER_REMOTES => {
                if ref_.type_ != ReferenceType::TRACKED_REMOTE && ref_.type_ != ReferenceType::REMOTE {
                    return true;
                }
            }
            REFS_FILTER_NONE => {
                if ref_.type_ == ReferenceType::STASH
                    || ref_.type_ == ReferenceType::NOTE
                    || ref_.type_ == ReferenceType::PREFETCH
                    || (strcmp(&fmt.start, b"hide:") == 0 && fmt.end.is_empty())
                {
                    return true;
                }
            }
            REFS_FILTER_ALL => {}
        }
    }

    let reference = Reference {
        author: None,
        author_time: Time::default(),
        committer: None,
        commit_time: Time::default(),
        title: TextRef::default(),
        ref_,
    };
    let Some(line) = add_line_alloc(view, reference, LINE_DEFAULT, is_all) else {
        return false;
    };

    view_column_info_update(view, line);

    true
}

/// `static const char **refs_argv`
static REFS_ARGV: Global<Argv> = Global::new(Argv::new());

/// `refs_ops.open`: Open and read in all view content.
fn refs_open(view: V, flags: OpenFlags) -> StatusCode {
    let mut view = view;
    let refs_log = argv![
        "git",
        "log",
        encoding_arg(),
        "--no-color",
        "--date=raw",
        if opt().mailmap {
            "--pretty=format:%H%x00%aN <%aE> %ad%x00%cN <%cE> %cd%x00%s"
        } else {
            "--pretty=format:%H%x00%an <%ae> %ad%x00%cn <%ce> %cd%x00%s"
        },
        "--all",
        "--decorate-refs=",
        "--simplify-by-decoration"
    ];
    let mut name = REFS_ALL_NAME;

    if is_initial_view(view) {
        *REFS_ARGV.get() = opt_cmdline_args().take();
    }

    for arg in REFS_ARGV.get().iter() {
        if strncmp(arg, b"--tags", 6) == 0 {
            *REFS_FILTER.get() = REFS_FILTER_TAGS;
            name = REFS_TAGS_NAME;
        } else if strncmp(arg, b"--branches", 10) == 0 {
            *REFS_FILTER.get() = REFS_FILTER_BRANCHES;
            name = REFS_BRANCHES_NAME;
        } else if strncmp(arg, b"--remotes", 9) == 0 {
            *REFS_FILTER.get() = REFS_FILTER_REMOTES;
            name = REFS_REMOTES_NAME;
        } else if strncmp(arg, b"--all", 5) == 0 {
            *REFS_FILTER.get() = REFS_FILTER_ALL;
        }
    }

    if REFS_ALL.get().is_none() {
        /* calloc(): type 0 (REFERENCE_HEAD), empty id, not valid. */
        let ref_: &'static Ref = crate::refdb::new_detached_ref(name.as_bytes());

        *REFS_ALL.get() = Some(ref_);
    }

    let code = begin_update(view, None, Some(&refs_log), OPEN_RELOAD);
    if code != SUCCESS {
        return code;
    }

    /* Upstream issue #408: C resets the sort column to the ref name on every (re)load
     * (`view->lines == 0` always holds after the reload above) while keeping
     * `sort.reverse`.  Only pick the default column the first time, or after the column
     * list was replaced (which resets `sort.current` to the first column). */
    if view.lines() == 0 && *REFS_SORT_COLUMNS.get() != view.columns as usize {
        match get_view_column(view, ViewColumnType::REF) {
            Some(column) => view.sort.current = column,
            None => {
                view.sort.current = std::ptr::null_mut();
                die!("Failed to setup the refs view");
            }
        }
        *REFS_SORT_COLUMNS.get() = view.columns as usize;
    }
    if let Some(refs_all) = *REFS_ALL.get() {
        refs_open_visitor(view, refs_all);
    }
    foreach_ref(&mut |ref_| refs_open_visitor(view, ref_));
    resort_view(view, true);

    watch_register(&mut view.watch, WATCH_HEAD | WATCH_REFS);

    SUCCESS
}

/// `refs_ops.select`: Select a line.
fn refs_select(view: V, line: usize) {
    let mut view = view;
    let reference = *view.row::<Reference>(line);

    if refs_is_all(&reference) {
        string_ncopy(&mut view.ref_, SIZEOF_REF, REFS_ALL_NAME.as_bytes());
        return;
    }
    string_copy_rev(&mut view.ref_, &reference.ref_.id);
    string_copy_rev(&mut view.env().head, &reference.ref_.id);
    string_ncopy(&mut view.env().ref_, SIZEOF_STR, reference.ref_.name());
    ref_update_env(view.env(), reference.ref_, false);
    view.env().blob.clear();
}

/// `refs_ops`
pub static REFS_OPS: ViewOps = ViewOps {
    type_: "reference",
    id: OpsId::Head,
    flags: ViewFlag(VIEW_REFRESH.0 | VIEW_SORTABLE.0 | VIEW_LOG_LIKE.0),
    private_new: None,
    open: refs_open,
    read: Some(refs_read),
    draw: crate::draw::view_column_draw,
    request: refs_request,
    grep: crate::view::view_column_grep,
    select: refs_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::AUTHOR) | view_column_bit(ViewColumnType::COMMITTER) | view_column_bit(ViewColumnType::COMMIT_TITLE) | view_column_bit(ViewColumnType::DATE) | view_column_bit(ViewColumnType::ID) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::REF),
    get_column_data: Some(refs_get_column_data),
};

/// `DEFINE_VIEW(refs)`: `struct view refs_view`.
pub static REFS_VIEW: Global<View> = Global::new(View::new("refs", &REFS_OPS));

/// `&refs_view`
#[inline]
pub fn refs_view() -> V {
    V::from_global(&REFS_VIEW)
}

/// `open_refs_view(prev, flags)`
#[inline]
pub fn open_refs_view(prev: Option<V>, flags: OpenFlags) {
    open_view(prev, refs_view(), flags);
}

