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

//! grep.c / grep.h — the grep view.

use crate::argv::{argv_append_array, argv_free, argv_from_string_no_quotes, Argv};
use crate::blob::{blob_view, open_blob_view};
use crate::display::{open_editor, report_clear, view_is_displayed};
use crate::io::io_memchr;
use crate::line::{LINE_DEFAULT, LINE_DELIMITER, LINE_FILE};
use crate::options::{opt_cmdline_args, ViewColumnOptions};
use crate::parse::get_path;
use crate::prompt::read_prompt;
use crate::prompt_history::HistoryKind;
use crate::repo::repo;
use crate::request::*;
use crate::string::{atoi, cstr, strchr, strcmp, string_copy_rev, string_ncopy, BString};
use crate::tig::{SIZEOF_REF, SIZEOF_STR};
use crate::types::{ViewColumnType, FILENAME_ALWAYS, FILENAME_NO};
use crate::util::{detach, Global, StatusCode};
use crate::view::*;
use crate::wrap::view_line_of;

/// `struct grep_line`: the row type of the grep view (matched lines only; 16 bytes).  The
/// text lives in the row store's arena, the file name (C: pointer into the `get_path()`
/// cache) in [`GREP_FILES`].
#[derive(Clone, Copy)]
struct GrepLine {
    /// Index into [`GREP_FILES`].
    file: u32,
    /// The `atoi()` of the line number as printed by git (see [`GrepLine::lineno`]).
    lineno: i32,
    text: TextRef,
}

impl GrepLine {
    /// C `grep->lineno` (`unsigned long`): `atoi(lineno)`, minus one when positive.
    #[inline]
    fn lineno(&self) -> u64 {
        let lineno = self.lineno as i64 as u64;

        if lineno > 0 {
            lineno - 1
        } else {
            lineno
        }
    }
}

/// The file names (interned by `get_path()`) of the rows of the grep view, one entry per
/// run of lines of the same file.  Kept outside the private state because the rows of the
/// previous load outlive it (the state is zeroed before `grep_open()` runs, the lines are
/// only dropped when `begin_update()` resets the view).
static GREP_FILES: Global<Vec<&'static [u8]>> = Global::new(Vec::new());

/// A `struct grep_line` as C code sees it: `file`, `lineno` and `text` of any line.
#[derive(Clone, Copy)]
struct Grep {
    file: &'static [u8],
    lineno: u64,
    text: &'static [u8],
}

/// `struct grep_state`: the grep view's private state.
#[derive(Debug, Default)]
pub struct GrepState {
    /// The file of the previous line (C: pointer into the `get_path()` cache).
    pub last_file: Option<&'static [u8]>,
    pub no_file_group: bool,
}

/// C compares `get_path()` pointers: interned, so the same pointer means the same name.
#[inline]
fn same_file(last_file: Option<&'static [u8]>, file: &'static [u8]) -> bool {
    last_file.is_some_and(|last_file| std::ptr::eq(last_file, file) || last_file == file)
}

fn grep_get_line(view: V, line: usize) -> Grep {
    let type_ = view.line[line].type_;

    if type_ == LINE_DEFAULT {
        let grep_line: &'static GrepLine = view.row::<GrepLine>(line);

        return Grep {
            file: GREP_FILES.get().get(grep_line.file as usize).copied().unwrap_or(b""),
            lineno: grep_line.lineno(),
            text: detach(view.rows::<GrepLine>().text(grep_line.text)),
        };
    }

    /* C: a static, otherwise zeroed, `struct grep_line`. */
    Grep { file: if type_ == LINE_DELIMITER { b"" } else { get_path(box_text(view, line)) }, lineno: 0, text: b"" }
}

/// A static `struct view_column` with the given type.
fn static_column(column: &'static Global<Option<ViewColumn>>, type_: ViewColumnType) -> &'static mut ViewColumn {
    let column = column.get().get_or_insert_with(|| ViewColumn {
        next: std::ptr::null_mut(),
        type_,
        width: 0,
        prev_opt: ViewColumnOptions::default(),
        opt: ViewColumnOptions::default(),
        hidden: false,
    });

    column.type_ = type_;
    column
}

/// `grep_ops.get_column_data`: Extract the column data of a line.
fn grep_get_column_data(view: V, line: usize, column_data: &mut ViewColumnData) -> bool {
    let grep = grep_get_line(view, line);

    if view.line[line].type_ == LINE_DELIMITER {
        static SEPARATOR_COLUMN: Global<Option<ViewColumn>> = Global::new(None);

        column_data.section = static_column(&SEPARATOR_COLUMN, ViewColumnType::TEXT);
        column_data.text = Some(b"--");
        return true;
    }

    if !grep.file.is_empty() && grep.text.is_empty() {
        static FILE_NAME_COLUMN: Global<Option<ViewColumn>> = Global::new(None);
        let file_name_column = static_column(&FILE_NAME_COLUMN, ViewColumnType::FILE_NAME);

        file_name_column.opt.file_name.display = FILENAME_ALWAYS;

        column_data.section = file_name_column;
    }

    column_data.line_number = Some(grep.lineno + 1);
    column_data.file_name = Some(grep.file);
    column_data.text = Some(grep.text);
    true
}

/// `grep_ops.select`: Select a line.
fn grep_select(view: V, line: usize) {
    let mut view = view;
    let grep = grep_get_line(view, line);
    let text = grep.text;
    let env = view.env();

    if grep.file.is_empty() {
        return;
    }
    match strchr(grep.file, b':') {
        Some(sep) => {
            string_ncopy(&mut env.ref_, SIZEOF_STR, &grep.file[..sep]);
            string_ncopy(&mut env.file, SIZEOF_STR, &grep.file[sep + 1..]);
        }
        None => {
            env.ref_.clear();
            string_ncopy(&mut env.file, SIZEOF_STR, grep.file);
        }
    }
    string_ncopy(&mut view.ref_, SIZEOF_REF, grep.file);
    env.lineno = grep.lineno.wrapping_add(1);
    string_ncopy(&mut env.text, SIZEOF_STR, text);
    env.blob.clear();
}

/// `static const char *grep_args[]`
static GREP_ARGS: [&str; 6] = ["git", "grep", "--no-color", "-n", "-z", "--full-name"];

/// `static const char **grep_argv`
static GREP_ARGV: Global<Argv> = Global::new(Argv::new());

#[cold]
#[inline(never)]
fn grep_prompt() -> bool {
    let mut argv = Argv::new();
    let grep = read_prompt(b"grep: ", HistoryKind::Search);

    report_clear();

    let Some(grep) = grep else {
        return false;
    };
    if cstr(&grep).is_empty() || !argv_from_string_no_quotes(&mut argv, &grep) {
        return false;
    }
    if !GREP_ARGV.get().is_null() {
        argv_free(GREP_ARGV.get());
    }
    argv_append_array(GREP_ARGV.get(), &argv)
}

/// C `open_grep_view(prev)`.
#[inline(never)]
pub fn open_grep_view(prev: Option<V>) {
    let mut view = grep_view();
    let in_grep_view = prev == Some(view);

    if (prev.is_none() && is_initial_view(view)) || (view.lines() != 0 && !in_grep_view) {
        open_view(prev, view, OPEN_DEFAULT);
    } else if grep_prompt() {
        clear_position(&mut view.pos);
        open_view(prev, view, OPEN_RELOAD);
    }
}

/// `grep_ops.open`: Open and read in all view content.
fn grep_open(view: V, flags: OpenFlags) -> StatusCode {
    let state = view.private::<GrepState>();
    let mut argv = Argv::new();

    if is_initial_view(view) {
        *GREP_ARGV.get() = opt_cmdline_args().take();
    }

    if !argv_append_array(&mut argv, &GREP_ARGS) || !argv_append_array(&mut argv, GREP_ARGV.get()) {
        return StatusCode::ERROR_OUT_OF_MEMORY;
    }

    {
        let column = get_view_column(view, ViewColumnType::FILE_NAME);

        state.no_file_group = match column {
            None => true,
            Some(column) => column.opt.file_name.display != FILENAME_NO,
        };
    }

    let code = begin_update(view, None, Some(&argv), flags);

    /* The file names can go once the rows that refer to them are gone. */
    if view.lines() == 0 {
        GREP_FILES.get().clear();
    }
    code
}

/// `grep_ops.request`: Handle a request for the selected line.
fn grep_request(view: V, request: Request, line: usize) -> Request {
    let grep = grep_get_line(view, line);
    let mut file_view = blob_view();
    let env = view.env();

    match request {
        REQ_REFRESH => {
            refresh_view(view);
            REQ_NONE
        }

        REQ_ENTER => {
            if grep.file.is_empty() {
                return REQ_NONE;
            }
            if file_view.parent == Some(view)
                && file_view.prev == Some(view)
                && same_file(view.private::<GrepState>().last_file, grep.file)
                && view_is_displayed(file_view)
            {
                if !grep.text.is_empty() {
                    select_view_line(file_view, view_line_of(file_view, grep.lineno as usize + 1));
                    update_view_title(file_view);
                }
            } else {
                let flags = if view_is_displayed(view) { OPEN_SPLIT } else { OPEN_DEFAULT };

                clear_position(&mut file_view.pos);
                env.goto_lineno = grep.lineno;
                env.blob.clear();

                if !env.ref_.is_empty() {
                    let ref_: BString = env.ref_.clone();

                    string_copy_rev(&mut env.commit, &ref_);
                    open_blob_view(Some(view), flags);
                } else {
                    let exec_dir: BString = cstr(&repo().exec_dir).to_vec();
                    let file_argv = argv![&exec_dir, grep.file];

                    open_argv(Some(view), file_view, &file_argv, Some(&exec_dir), flags | OPEN_RELOAD);
                }
            }
            view.private::<GrepState>().last_file = Some(grep.file);
            REQ_NONE
        }

        REQ_EDIT => {
            if env.file.is_empty() {
                return request;
            }
            let file: BString = env.file.clone();

            open_editor(&file, env.lineno as u32);
            REQ_NONE
        }

        REQ_VIEW_BLAME => {
            env.goto_lineno = grep.lineno;
            request
        }

        _ => request,
    }
}

/// `grep_ops.read`: Read one line (`None`: end of data); updates `view.line`.
fn grep_read(view: V, buf: Option<&mut [u8]>, _force_stop: bool) -> bool {
    let mut view = view;
    let state = view.private::<GrepState>();

    let Some(buf) = buf else {
        state.last_file = None;
        if view.lines() == 0 {
            view.ref_.clear();
            report!("No matches found");
        }
        return true;
    };
    let buf: &[u8] = buf;

    if strcmp(buf, b"--") == 0 {
        return add_line_nodata(view, LINE_DELIMITER).is_some();
    }

    let lineno = io_memchr(buf, Some(0), 0);
    let text = io_memchr(buf, lineno, 0);

    /*
     * No data indicates binary file matches, e.g.:
     *	> git grep vertical- -- test
     *	test/graph/20-tig-all-long-test:● │ Add "auto" vertical-split
     *	Binary file test/graph/20-tig-all-long-test.in matches
     */
    let (Some(lineno), Some(text)) = (lineno, text) else {
        return true;
    };

    let text = cstr(&buf[text..]);

    let file = get_path(buf);

    if !state.no_file_group && !same_file(state.last_file, file) && add_line_text(view, file, LINE_FILE).is_none() {
        return false;
    }

    /* The matches of a file come in one run: one table entry per run is enough. */
    let files = GREP_FILES.get();

    if files.is_empty() || !same_file(state.last_file, file) {
        files.push(file);
    }

    let grep = GrepLine { file: (files.len() - 1) as u32, lineno: atoi(&buf[lineno..]), text: view.rows::<GrepLine>().add_text(text) };

    let Some(line) = add_line_alloc(view, grep, LINE_DEFAULT, false) else {
        return false;
    };

    view_column_info_update(view, line);

    state.last_file = Some(file);

    true
}

/// `grep_ops`
pub static GREP_OPS: ViewOps = ViewOps {
    type_: "line",
    id: OpsId::None,
    flags: ViewFlag(VIEW_REFRESH.0 | VIEW_GREP_LIKE.0),
    private_new: Some(new_private::<GrepState>),
    open: grep_open,
    read: Some(grep_read),
    draw: crate::draw::view_column_draw,
    request: grep_request,
    grep: crate::view::view_column_grep,
    select: grep_select,
    done: None,
    column_bits: view_column_bit(ViewColumnType::FILE_NAME) | view_column_bit(ViewColumnType::LINE_NUMBER) | view_column_bit(ViewColumnType::TEXT),
    get_column_data: Some(grep_get_column_data),
};

/// `DEFINE_VIEW(grep)`: `struct view grep_view`.
pub static GREP_VIEW: Global<View> = Global::new(View::new("grep", &GREP_OPS));

/// `&grep_view`
#[inline]
pub fn grep_view() -> V {
    V::from_global(&GREP_VIEW)
}
