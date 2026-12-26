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

//! tig.c / tig.h — global constants, the view table definition and the program entry.

use crate::argv::{argv_append, argv_append_array, argv_contains, argv_env, argv_parse_rev_flag, Argv};
use crate::blame::open_blame_view;
use crate::blob::open_blob_view;
use crate::curses::{self, getbegyx, getmouse, wnoutrefresh, BUTTON1_PRESSED, BUTTON2_PRESSED, BUTTON4_PRESSED, BUTTON5_PRESSED, KEY_MOUSE, MEVENT, OK};
use crate::diff::open_diff_view;
use crate::display::{
    current_view, display, displayed_views, foreach_displayed_view, init_display, init_tty, redraw_display, report_clear,
    set_current_view, view_is_displayed,
};
use crate::draw::draw_view_line;
use crate::grep::open_grep_view;
use crate::help::open_help_view;
use crate::main_view::main_start_early;
use crate::io::{io_run_load, Io, ENCODING_UTF8};
use crate::keys::{get_key_name, get_keybinding, get_run_request, get_view_key, key_to_value, Key, KeymapRef};
use crate::line::{LineType, LINE_DIFF_STAT, LINE_DIRECTORY};
use crate::log::open_log_view;
use crate::main_view::open_main_view;
use crate::options::{load_git_config, load_options, opt, opt_cmdline_args, opt_iconv_out, update_options_from_argv};
use crate::pager::open_pager_view;
use crate::prompt::{
    exec_run_request, open_prompt, prompt_init, prompt_menu, read_prompt_incremental, run_prompt_command, Input, InputStatus,
    INPUT_CANCEL, INPUT_OK, INPUT_STOP,
};
use crate::refdb::load_refs;
use crate::reflog::open_reflog_view;
use crate::refs::open_refs_view;
use crate::repo::{load_repo_info, repo};
use crate::request::*;
use crate::search::{find_next, search_view};
use crate::stage::open_stage_view;
use crate::stash::open_stash_view;
use crate::status::open_status_view;
use crate::string::{atoi, getenv, strcmp, string_copy_rev, string_isnumber, string_rev_is_null, to_cstring, BString};
use crate::tree::{open_tree_view, tree_view};
use crate::util::{get_status_message, oputs, StatusCode, DIE_CALLBACK, ERROR_OUT_OF_MEMORY, SUCCESS};
use crate::view::*;

/// `TIG_VERSION` (see build.rs: `$TIG_VERSION` at build time or the version of the package).
pub const TIG_VERSION: &str = env!("TIG_VERSION");
/// `SYSCONFDIR` (see build.rs: `$SYSCONFDIR` at build time, default `$HOME/etc` like an
/// unconfigured upstream `make`).
pub const SYSCONFDIR: &str = env!("TIG_SYSCONFDIR");

pub const SIZEOF_STR: usize = 1024; /* Default string size. */
pub const SIZEOF_MED_STR: usize = 8192; /* Medium string size. */
pub const SIZEOF_REF: usize = 256; /* Size of symbolic or hash ID. */
pub const SIZEOF_REV: usize = 65; /* Holds a SHA-1 or SHA-256 and an ending NUL. */

/// `BUFSIZ` of glibc (used as buffer size / chunk size in a few places).
pub const BUFSIZ: usize = 8192;

/// This color name can be used to refer to the default term colors.
pub const COLOR_DEFAULT: i32 = -1;

/// `ICONV_NONE`: `(iconv_t) -1`.
pub const ICONV_NONE: libc::iconv_t = usize::MAX as libc::iconv_t;
pub const ICONV_TRANSLIT: &str = "//TRANSLIT";

pub const MIN_VIEW_HEIGHT: i32 = 4;
pub const MIN_VIEW_WIDTH: i32 = 4;
pub const VSPLIT_SCALE: f64 = 0.5;

/* Some ASCII-shorthands fitted into the ncurses namespace. */

/// `KEY_CTL(x)`: `KEY_CTL('a') == ^A == 1`.
#[inline]
pub const fn key_ctl(x: i32) -> i32 {
    x & 0x1f
}
pub const KEY_TAB: i32 = b'\t' as i32;
pub const KEY_RETURN: i32 = b'\r' as i32;
pub const KEY_ESC: i32 = 27;

pub use curses::KEY_MAX;

/// `VIEW_INFO`: `(ID, name)` of all views in definition order.  The index in this table is
/// the view index used by `get_view()` and the offset of the `REQ_VIEW_*` requests.
pub const VIEW_INFO: [(&str, &str); 14] = [
    ("MAIN", "main"),
    ("DIFF", "diff"),
    ("LOG", "log"),
    ("REFLOG", "reflog"),
    ("TREE", "tree"),
    ("BLOB", "blob"),
    ("BLAME", "blame"),
    ("REFS", "refs"),
    ("STATUS", "status"),
    ("STAGE", "stage"),
    ("STASH", "stash"),
    ("GREP", "grep"),
    ("PAGER", "pager"),
    ("HELP", "help"),
];

/// `toggle_menu_items` (`TOGGLE_MENU_INFO`): the entries of the "Toggle option" menu, also
/// listed by the help view.  (No `{ 0 }` terminator entry.)
pub static TOGGLE_MENU_ITEMS: [crate::prompt::MenuItem; 18] = {
    use crate::prompt::MenuItem;
    const fn item(hotkey: u8, text: &'static str, data: &'static str) -> MenuItem {
        MenuItem { hotkey: hotkey as i32, text, data }
    }
    [
        item(b'.', "line numbers", "line-number"),
        item(b'D', "dates", "date"),
        item(b'A', "author", "author"),
        item(b'T', "committer", "committer"),
        item(b'~', "graphics", "line-graphics"),
        item(b'g', "revision graph", "commit-title-graph"),
        item(b'#', "file names", "file-name"),
        item(b'*', "file sizes", "file-size"),
        item(b'W', "space changes", "ignore-space"),
        item(b'l', "commit order", "commit-order"),
        item(b'F', "reference display", "commit-title-refs"),
        item(b'C', "local change display", "show-changes"),
        item(b'X', "commit ID display", "id"),
        item(b'%', "file filtering", "file-filter"),
        item(b'^', "revision filtering", "rev-filter"),
        item(b'$', "commit title overflow display", "commit-title-overflow"),
        item(b'd', "untracked directory info", "status-show-untracked-dirs"),
        item(b'|', "view split", "vertical-split"),
    ]
};

/*
 * Option management
 */

#[cold]
#[inline(never)]
fn toggle_option(view: V) {
    let mut i = 0;

    if !prompt_menu(b"Toggle option", &TOGGLE_MENU_ITEMS, &mut i) {
        return;
    }

    let toggle_argv = argv!["toggle", TOGGLE_MENU_ITEMS[i as usize].data];
    run_prompt_command(Some(view), &toggle_argv);
}

/*
 * View opening
 */

#[inline(never)]
fn open_run_request(view: V, request: Request) -> Request {
    let Some(req) = get_run_request(request) else {
        report!("Unknown run request");
        return REQ_NONE;
    };

    exec_run_request(view, req)
}

/*
 * User request switch noodle
 */

/// C `view_driver(view, request)`; `view` is `None` (C `NULL`) until the first view has
/// been opened.
#[inline(never)]
fn view_driver(view: Option<V>, request: Request) -> bool {
    let mut request = request;

    if request == REQ_NONE {
        return true;
    }

    if request >= REQ_RUN_REQUESTS {
        request = open_run_request(view.expect("run request without a view"), request);

        // exit quickly rather than going through view_request and back
        if request == REQ_QUIT {
            return false;
        }
    }

    request = view_request(view, request);
    if request == REQ_NONE {
        return true;
    }

    /* Only the view opening requests are ever issued without a view. */
    let current = || view.expect("request without a view");

    match request {
        REQ_MOVE_UP
        | REQ_MOVE_DOWN
        | REQ_MOVE_PAGE_UP
        | REQ_MOVE_PAGE_DOWN
        | REQ_MOVE_HALF_PAGE_UP
        | REQ_MOVE_HALF_PAGE_DOWN
        | REQ_MOVE_FIRST_LINE
        | REQ_MOVE_LAST_LINE
        | REQ_MOVE_WHEEL_DOWN
        | REQ_MOVE_WHEEL_UP => move_view(current(), request),

        REQ_SCROLL_FIRST_COL
        | REQ_SCROLL_LEFT
        | REQ_SCROLL_RIGHT
        | REQ_SCROLL_LINE_DOWN
        | REQ_SCROLL_LINE_UP
        | REQ_SCROLL_PAGE_DOWN
        | REQ_SCROLL_PAGE_UP
        | REQ_SCROLL_HALF_PAGE_DOWN
        | REQ_SCROLL_HALF_PAGE_UP
        | REQ_SCROLL_WHEEL_DOWN
        | REQ_SCROLL_WHEEL_UP => scroll_view(current(), request),

        REQ_VIEW_GREP => open_grep_view(view),

        REQ_VIEW_MAIN => open_main_view(view, OPEN_DEFAULT),
        REQ_VIEW_DIFF => {
            if view.is_some_and(|view| string_rev_is_null(&view.env().commit)) {
                open_stage_view(view, None, LineType(0), OPEN_DEFAULT);
            } else {
                open_diff_view(view, OPEN_DEFAULT);
            }
        }
        REQ_VIEW_LOG => open_log_view(view, OPEN_DEFAULT),
        REQ_VIEW_REFLOG => open_reflog_view(view, OPEN_DEFAULT),
        REQ_VIEW_TREE => open_tree_view(view, OPEN_DEFAULT),
        REQ_VIEW_HELP => open_help_view(view, OPEN_DEFAULT),
        REQ_VIEW_REFS => open_refs_view(view, OPEN_DEFAULT),
        REQ_VIEW_BLAME => open_blame_view(view, OPEN_DEFAULT),
        REQ_VIEW_BLOB => open_blob_view(view, OPEN_DEFAULT),
        REQ_VIEW_STATUS => open_status_view(view, false, OPEN_DEFAULT),
        REQ_VIEW_STAGE => open_stage_view(view, None, LineType(0), OPEN_DEFAULT),
        REQ_VIEW_PAGER => open_pager_view(view, OPEN_DEFAULT),
        REQ_VIEW_STASH => open_stash_view(view, OPEN_DEFAULT),

        REQ_NEXT | REQ_PREVIOUS => {
            let view = current();

            if let Some(parent) = view.parent.filter(|_| !*crate::display::CURRENT_VIEW_FOCUSED_BY_USER.get()) {
                let line = parent.pos.lineno;

                view_request(Some(parent), request);
                move_view(parent, request);
                if view_is_displayed(parent) {
                    update_view_title(parent);
                }
                if line != parent.pos.lineno
                    && !(parent == tree_view() && parent.line[parent.pos.lineno].type_ == LINE_DIRECTORY)
                {
                    end_update(view, true);
                    view_request(Some(parent), REQ_ENTER);
                }
            } else {
                move_view(view, request);
            }
        }

        REQ_VIEW_NEXT => {
            let view = current();
            let nviews = displayed_views();
            let next_view = if nviews != 0 { (current_view() + 1) % nviews } else { current_view() };
            let next = display()[next_view];

            if next_view == current_view() {
                report!("Only one view is displayed");
                return true;
            }
            let next = next.expect("displayed view");

            set_current_view(next_view);
            *crate::display::CURRENT_VIEW_FOCUSED_BY_USER.get() = true;
            /* Blur out the title and cursor of the previous view. */
            update_view_title(view);
            draw_view_line(view, view.pos.lineno.wrapping_sub(view.pos.offset) as u32);
            wnoutrefresh(view.win);
            /* Brighten the title and cursor of the next view. */
            report_clear();
            draw_view_line(next, next.pos.lineno.wrapping_sub(next.pos.offset) as u32);
            wnoutrefresh(next.win);
        }
        REQ_REFRESH => report!("Refreshing is not supported by the %s view", current().name),

        REQ_PARENT => report!("Moving to parent is not supported by the %s view", current().name),

        REQ_BACK => report!("Going back is not supported by the %s view", current().name),

        REQ_MAXIMIZE => {
            if displayed_views() == 2 {
                maximize_view(current(), true);
            }
        }

        REQ_OPTIONS => toggle_option(current()),

        REQ_SEARCH | REQ_SEARCH_BACK => search_view(current(), request),

        REQ_FIND_NEXT | REQ_FIND_PREV => find_next(current(), request),

        REQ_MOVE_NEXT_MERGE | REQ_MOVE_PREV_MERGE => {
            report!("Moving between merge commits is not supported by the %s view", current().name)
        }

        REQ_STOP_LOADING => {
            for view in foreach_view() {
                if view.pipe {
                    report!("Stopped loading the %s view", view.name);
                    end_update(view, true);
                }
                if view_is_displayed(view) {
                    update_view_title(view);
                }
            }
        }

        REQ_SHOW_VERSION => {
            report!("tig-rs-%s", TIG_VERSION);
            return true;
        }

        REQ_SCREEN_REDRAW => redraw_display(true),

        REQ_EDIT => report!("Nothing to edit"),

        REQ_ENTER => report!("Nothing to enter"),

        REQ_VIEW_CLOSE_NO_QUIT | REQ_VIEW_CLOSE | REQ_QUIT => {
            if request != REQ_QUIT {
                let mut view = current();

                /* XXX: Mark closed views by letting view->prev point to the
                 * view itself. Parents to closed view should never be
                 * followed. */
                if let Some(prev) = view.prev {
                    if prev != view {
                        end_update(view, true);
                        maximize_view(prev, true);
                        view.prev = Some(view);
                        view.parent = None;
                        return true;
                    }
                }
                if request == REQ_VIEW_CLOSE_NO_QUIT {
                    report!("Can't close last remaining view");
                    return true;
                }
                /* Fall-through */
            }
            for view in foreach_view() {
                end_update(view, true);
            }
            return false;
        }

        _ => {
            report!("Unknown key, press %s for help", get_view_key(current(), REQ_VIEW_HELP));
            return true;
        }
    }

    true
}

/*
 * Main
 */

const USAGE_STRING: &str = concat!(
    "tig-rs ",
    env!("TIG_VERSION"),
    " \n",
    "\n",
    "Usage: tig-rs        [options] [revs] [--] [paths]\n",
    "   or: tig-rs log    [options] [revs] [--] [paths]\n",
    "   or: tig-rs show   [options] [revs] [--] [paths]\n",
    "   or: tig-rs reflog [options] [revs]\n",
    "   or: tig-rs blame  [options] [rev] [--] path\n",
    "   or: tig-rs grep   [options] [pattern]\n",
    "   or: tig-rs refs   [options]\n",
    "   or: tig-rs stash  [options]\n",
    "   or: tig-rs status\n",
    "   or: tig-rs <      [git command output]\n",
    "\n",
    "Options:\n",
    "  +<number>       Select line <number> in the first view\n",
    "  --describe      git-describe arguments e.g: --describe=\"--exclude 'next-*' --contains\"\n",
    "  -v, --version   Show version and exit\n",
    "  -h, --help      Show help message and exit\n",
    "  -C <path>       Start in <path>"
);

/// The words of a `--describe=<args>` value: split at spaces, one pair of matching quotes
/// around a word is dropped (so a quoted word cannot contain a space) and empty words are
/// skipped.  (C splits `argv_env.describe` in place each time the diff view loads, which
/// leaves only the first word for every load after the first; splitting once here fixes
/// that.)
#[cold]
#[inline(never)]
fn parse_describe_args(args: &[u8]) -> Vec<BString> {
    args.split(|&c| c == b' ')
        .map(|word| match word {
            [b'\'', inner @ .., b'\''] | [b'"', inner @ .., b'"'] => inner,
            [b'\''] | [b'"'] => &word[1..],
            _ => word,
        })
        .filter(|word| !word.is_empty())
        .map(|word| word.to_vec())
        .collect()
}

/// C `usage(message)`: die with the message followed by the usage text.
pub fn usage(message: &[u8]) -> ! {
    die!("%s\n\n%s", message, USAGE_STRING);
}

fn read_filter_args(filter_args: &mut Argv, name: &[u8]) -> StatusCode {
    if argv_append(filter_args, name) {
        SUCCESS
    } else {
        ERROR_OUT_OF_MEMORY
    }
}

fn filter_rev_parse(args: &mut Argv, arg1: &str, arg2: &str, argv: &[BString]) -> bool {
    let rev_parse_argv = argv!["git", "rev-parse", arg1, arg2];
    let mut all_argv = Argv::new();
    let mut io = Io::new();

    if !argv_append_array(&mut all_argv, &rev_parse_argv)
        || !argv_append_array(&mut all_argv, argv)
        || io_run_load(&mut io, &all_argv, b"\n", &mut |name: &[u8], value: &[u8]| read_filter_args(args, name)) != SUCCESS
    {
        die!("Failed to split arguments");
    }

    io.status == 0
}

/// Issue #1174: git rejected the arguments.  Ask it again for the reason and say so when an
/// abbreviated object id is ambiguous, instead of only claiming that nothing matches.
#[cold]
fn die_no_revisions(argv: &[BString]) -> ! {
    use crate::io::{io_done, io_exec, io_get, IO_RD, IO_RD_WITH_STDERR};

    let rev_parse_argv = argv!["git", "rev-parse", "--no-revs", "--no-flags"];
    let mut all_argv = Argv::new();
    let mut io = Io::new();
    let mut reason = BString::new();

    if argv_append_array(&mut all_argv, &rev_parse_argv)
        && argv_append_array(&mut all_argv, argv)
        && io_exec(&mut io, IO_RD, None, &[b"LC_ALL=C".to_vec()], &all_argv, IO_RD_WITH_STDERR)
    {
        while let Some(line) = io_get(&mut io, b'\n', true) {
            let line = crate::string::cstr(line);

            /* "error: short object ID 1234 is ambiguous" ("short SHA1" before git 2.31) */
            if reason.is_empty() && line.starts_with(b"error: short ") && line.ends_with(b" is ambiguous") {
                reason.extend_from_slice(&line[b"error: ".len()..]);
            }
        }
        io_done(&mut io);
    }

    if !reason.is_empty() {
        die!("No revisions match the given arguments: %s.", reason);
    }
    die!("No revisions match the given arguments.");
}

#[inline(never)]
fn filter_options(argv: Argv, request: Request) {
    let mut argv = argv;
    let mut flags = Argv::new();

    update_options_from_argv(&mut argv);

    if request == REQ_VIEW_GREP || request == REQ_VIEW_REFS {
        *opt_cmdline_args() = argv;
        return;
    }

    /* Add known revision arguments in opt_rev_args and use
     * git-rev-parse to filter out the remaining options.
     */
    {
        let args = argv.vec();
        let mut flags_pos = 0;
        let mut next = 0;

        while next < args.len() {
            if strcmp(&args[next], b"--") == 0 {
                /* Keep "--" and everything after it; C then steps past the
                 * terminating NULL into the zeroed rest of the array, which ends
                 * the loop. */
                while next < args.len() {
                    args.swap(flags_pos, next);
                    flags_pos += 1;
                    next += 1;
                }
                break;
            } else if argv_parse_rev_flag(&args[next], None) {
                argv_append(&mut opt().rev_args, &args[next]);
            } else {
                args.swap(flags_pos, next);
                flags_pos += 1;
                string_copy_rev(&mut argv_env().head, &args[flags_pos - 1]);
            }
            next += 1;
        }

        args.truncate(flags_pos);
    }

    if !filter_rev_parse(&mut opt().file_args, "--no-revs", "--no-flags", &argv) && request != REQ_VIEW_BLAME {
        die_no_revisions(&argv);
    }
    filter_rev_parse(&mut flags, "--flags", "--no-revs", &argv);

    if !flags.is_null() {
        let args = flags.vec();
        let mut flags_pos = 0;

        for next in 0..args.len() {
            if argv_parse_rev_flag(&args[next], None) {
                argv_append(&mut opt().rev_args, &args[next]);
            } else {
                args.swap(flags_pos, next);
                flags_pos += 1;
            }
        }

        args.truncate(flags_pos);

        *opt_cmdline_args() = flags;
    }

    filter_rev_parse(&mut opt().rev_args, "--symbolic", "--revs-only", &argv);
}

extern "C" {
    /// ncurses `curses_version()`: `"ncurses <major>.<minor>.<patch>"`.
    fn curses_version() -> *const libc::c_char;
}

/// `NCURSES_VERSION "." NCURSES_VERSION_PATCH` (C: header constants; the library reports
/// the same numbers at run time).
fn ncurses_version() -> BString {
    let version = unsafe { crate::string::from_cstr(curses_version()) }.unwrap_or(b"");

    version.strip_prefix(b"ncurses ").unwrap_or(version).to_vec()
}

#[inline(never)]
fn parse_options(argv: &[Vec<u8>], pager_mode: bool) -> Request {
    let argc = argv.len();
    let mut request;
    let mut seen_dashdash = false;
    let mut filter_argv = Argv::new();
    let mut i = 1;

    request = if pager_mode { REQ_VIEW_PAGER } else { REQ_VIEW_MAIN };

    /* Options that must come before any subcommand. */
    while i < argc {
        let opt = &argv[i];
        if strcmp(opt, b"-C") == 0 && i + 1 < argc && argv[i + 1].first() != Some(&b'-') {
            i += 1;
            let dir = &argv[i];
            if unsafe { libc::chdir(to_cstring(dir).as_ptr()) } != 0 {
                die!("Failed to change directory to %s", dir);
            }
            i += 1;
            continue;
        } else {
            break;
        }
    }

    if i >= argc {
        return request;
    }

    let subcommand = &argv[i];
    i += 1;
    if strcmp(subcommand, b"status") == 0 {
        request = REQ_VIEW_STATUS;
    } else if strcmp(subcommand, b"blame") == 0 {
        request = REQ_VIEW_BLAME;
    } else if strcmp(subcommand, b"grep") == 0 {
        request = REQ_VIEW_GREP;
    } else if strcmp(subcommand, b"show") == 0 {
        request = REQ_VIEW_DIFF;
    } else if strcmp(subcommand, b"log") == 0 {
        request = REQ_VIEW_LOG;
    } else if strcmp(subcommand, b"reflog") == 0 {
        request = REQ_VIEW_REFLOG;
    } else if strcmp(subcommand, b"stash") == 0 {
        request = REQ_VIEW_STASH;
    } else if strcmp(subcommand, b"refs") == 0 {
        request = REQ_VIEW_REFS;
    } else {
        i -= 1; /* revisit option in loop below */
    }

    while i < argc {
        let opt = &argv[i];

        i += 1;

        // stop parsing our options after -- and let rev-parse handle the rest
        if !seen_dashdash {
            if strcmp(opt, b"--") == 0 {
                seen_dashdash = true;
            } else if let Some(args) = opt.strip_prefix(b"--describe=") {
                argv_env().describe = parse_describe_args(crate::string::cstr(args));
                continue;
            } else if strcmp(opt, b"-v") == 0 || strcmp(opt, b"--version") == 0 {
                oputs(&bformat!("tig-rs version %s\n", TIG_VERSION));
                oputs(&bformat!("%s version %s\n", "ncursesw", ncurses_version()));
                std::process::exit(0);
            } else if strcmp(opt, b"-h") == 0 || strcmp(opt, b"--help") == 0 {
                oputs(&bformat!("%s\n", USAGE_STRING));
                std::process::exit(0);
            } else if opt.len() >= 2 && opt[0] == b'+' && string_isnumber(&opt[1..]) {
                let lineno = atoi(&opt[1..]);

                argv_env().goto_lineno = if lineno > 0 { lineno as u64 - 1 } else { 0 };
                continue;
            }
        }

        if !argv_append(&mut filter_argv, opt) {
            die!("command too long");
        }
    }

    if !filter_argv.is_null() {
        filter_options(filter_argv, request);
    }

    request
}

#[inline(never)]
fn open_pager_mode(request: Request) -> Request {
    if request == REQ_VIEW_PAGER {
        /* Detect if the user requested the main view. */
        if argv_contains(&opt().rev_args, b"--stdin") {
            open_main_view(None, OPEN_FORWARD_STDIN);
        } else if argv_contains(opt_cmdline_args(), b"--pretty=raw") {
            open_main_view(None, OPEN_STDIN);
        } else {
            open_pager_view(None, OPEN_STDIN);
        }
    } else if request == REQ_VIEW_DIFF {
        if argv_contains(&opt().rev_args, b"--stdin") {
            open_diff_view(None, OPEN_FORWARD_STDIN);
        } else {
            open_diff_view(None, OPEN_STDIN);
        }
    } else {
        unsafe { libc::close(libc::STDIN_FILENO) };
        report!("Ignoring stdin.");
        return request;
    }

    REQ_NONE
}

fn find_clicked_view(event: &MEVENT) -> Option<V> {
    for (i, view) in foreach_displayed_view() {
        let (beg_y, beg_x) = getbegyx(view.win);

        if beg_y <= event.y && event.y < beg_y + view.height && beg_x <= event.x && event.x < beg_x + view.width {
            return Some(view);
        }
    }

    None
}

#[cold]
#[inline(never)]
fn handle_mouse_event() -> Request {
    let mut event = MEVENT::default();

    if getmouse(&mut event) != OK {
        return REQ_NONE;
    }

    let Some(view) = find_clicked_view(&event) else {
        return REQ_NONE;
    };

    if Some(view) != display()[current_view()] {
        return REQ_VIEW_NEXT;
    }

    if event.bstate & (BUTTON2_PRESSED | BUTTON5_PRESSED) != 0 {
        return if opt().mouse_wheel_cursor { REQ_MOVE_WHEEL_DOWN } else { REQ_SCROLL_WHEEL_DOWN };
    }

    if event.bstate & BUTTON4_PRESSED != 0 {
        return if opt().mouse_wheel_cursor { REQ_MOVE_WHEEL_UP } else { REQ_SCROLL_WHEEL_UP };
    }

    if event.bstate & BUTTON1_PRESSED != 0 {
        let (y, _) = getbegyx(view.win);
        let lineno = ((event.y - y) as i64 as usize).wrapping_add(view.pos.offset);

        if lineno == view.pos.lineno {
            /* Click is on the same line, perform an "ENTER"
             * unless we are outside of diffstat in diff as
             * that might move/scroll ... */
            if view_has_flags(view, VIEW_DIFF_LIKE) && view.line.get(lineno).is_none_or(|line| line.type_ != LINE_DIFF_STAT) {
                return REQ_NONE;
            }
            return REQ_ENTER;
        } else {
            select_view_line(view, lineno);
            update_view_title(view);
            report_clear();
        }
    }

    REQ_NONE
}

/*
 * Error handling.
 *
 * Inspired by code from src/util.c in ELinks
 * (f86be659718c0cd0a67f88b42f07044c23d0d028).
 */

extern "C" fn sighup_handler(sig: libc::c_int) {
    if let Some(die_callback) = *DIE_CALLBACK.get() {
        die_callback();
    }

    unsafe { libc::exit(libc::EXIT_SUCCESS) };
}

/// `struct key_combo` (C stores at most 16 keys).
struct KeyCombo {
    request: Request,
    keymap: KeymapRef,
    bufpos: usize,
    keys: usize,
    key: [Key; 16],
}

fn key_combo_handler(combo: &mut KeyCombo, input: &mut Input, key: &Key) -> InputStatus {
    let mut matches = 0;

    if key_to_value(key) == KEY_MOUSE {
        combo.request = handle_mouse_event();
        return INPUT_STOP;
    }

    if combo.keys != 0 && key_to_value(key) == KEY_ESC {
        return INPUT_CANCEL;
    }

    let sep = if combo.bufpos != 0 { " " } else { "Keys: " };
    string_format_from!(input.buf, SIZEOF_STR, &mut combo.bufpos, "%s%s", sep, get_key_name(std::slice::from_ref(key), false));
    if combo.keys >= combo.key.len() {
        /* C would overflow `combo->key[16]` here; no binding is that long. */
        combo.request = REQ_UNKNOWN;
        return INPUT_STOP;
    }
    combo.key[combo.keys] = *key;
    combo.keys += 1;
    combo.request = get_keybinding(combo.keymap, &combo.key[..combo.keys], Some(&mut matches));

    if combo.request == REQ_UNKNOWN {
        return if matches > 0 { INPUT_OK } else { INPUT_STOP };
    }
    INPUT_STOP
}

fn read_key_combo(keymap: KeymapRef) -> Request {
    let mut combo = KeyCombo { request: REQ_NONE, keymap, bufpos: 0, keys: 0, key: [Key::default(); 16] };
    let value = read_prompt_incremental(b"", false, false, &mut |input: &mut Input, key: &Key| key_combo_handler(&mut combo, input, key));

    if value.is_some() {
        combo.request
    } else {
        REQ_NONE
    }
}

#[inline]
fn die_if_failed(code: StatusCode, msg: &str) {
    if code != SUCCESS {
        die!("%s: %s", msg, get_status_message(code));
    }
}

extern "C" fn hangup_children() {
    unsafe {
        if libc::signal(libc::SIGHUP, libc::SIG_IGN) == libc::SIG_ERR {
            return;
        }
        libc::killpg(libc::getpid(), libc::SIGHUP);
    }
}

#[inline]
fn handle_git_prefix() -> StatusCode {
    let prefix: BString = match getenv("GIT_PREFIX") {
        Some(prefix) if !prefix.is_empty() => prefix.to_vec(),
        _ => return SUCCESS,
    };
    let mut cwd = [0 as libc::c_char; 4096];

    /*
     * GIT_PREFIX is set when tig is invoked as a git alias.
     * Tig expects to run from the subdirectory so clear the prefix
     * and set GIT_WORK_TREE accordingly.
     */
    unsafe {
        if libc::getcwd(cwd.as_mut_ptr(), cwd.len()).is_null() {
            return error!("Failed to read CWD");
        }
        if libc::setenv(c"GIT_WORK_TREE".as_ptr(), cwd.as_ptr(), 1) != 0 {
            return error!("Failed to set GIT_WORK_TREE");
        }
        if libc::chdir(to_cstring(&prefix).as_ptr()) != 0 {
            return error!("Failed to change directory to %s", prefix);
        }
        if libc::setenv(c"GIT_PREFIX".as_ptr(), c"".as_ptr(), 1) != 0 {
            return error!("Failed to clear GIT_PREFIX");
        }
    }

    SUCCESS
}

/// C `main(argc, argv)`.  `argv` are the raw process arguments (including argv[0]).
/// Returns the process exit status.
pub fn main(argv: Vec<Vec<u8>>) -> i32 {
    let mut codeset: Option<BString> = Some(ENCODING_UTF8.as_bytes().to_vec());
    let pager_mode = unsafe { libc::isatty(libc::STDIN_FILENO) } == 0;
    let mut request = parse_options(&argv, pager_mode);

    unsafe {
        if libc::signal(libc::SIGPIPE, libc::SIG_IGN) == libc::SIG_ERR {
            die!("Failed to setup signal handler");
        }

        if libc::signal(libc::SIGHUP, sighup_handler as extern "C" fn(libc::c_int) as libc::sighandler_t) == libc::SIG_ERR {
            die!("Failed to setup signal handler");
        }

        if !libc::setlocale(libc::LC_ALL, c"".as_ptr()).is_null() {
            codeset = crate::string::from_cstr(libc::nl_langinfo(libc::CODESET)).map(|codeset| codeset.to_vec());
        }
    }

    die_if_failed(handle_git_prefix(), "Failed to handle GIT_PREFIX");
    die_if_failed(load_repo_info(), "Failed to load repo info.");
    die_if_failed(load_options(), "Failed to load user config.");
    let opens_main_view = request == REQ_VIEW_MAIN && !repo().git_dir.is_empty();
    if opens_main_view {
        main_start_early();
    }
    die_if_failed(load_git_config(), "Failed to load repo config.");
    if opens_main_view {
        main_start_early();
    }

    init_tty();

    if opt().pgrp {
        unsafe { libc::atexit(hangup_children) };
    }

    prompt_init();

    /* Require a git repository unless when running in pager mode. */
    if repo().git_dir.is_empty() && request != REQ_VIEW_PAGER {
        die!("Not a git repository");
    }

    if let Some(codeset) = &codeset {
        if strcmp(codeset, ENCODING_UTF8.as_bytes()) != 0 {
            let mut translit = BString::new();
            let tocode = if string_format!(translit, SIZEOF_STR, "%s%s", codeset, ICONV_TRANSLIT) { &translit } else { codeset };
            let iconv_out = unsafe { libc::iconv_open(to_cstring(tocode).as_ptr(), to_cstring(ENCODING_UTF8.as_bytes()).as_ptr()) };

            *opt_iconv_out() = iconv_out;
            if iconv_out == ICONV_NONE {
                die!("Failed to initialize character set conversion");
            }
        }
    }

    die_if_failed(load_refs(false), "Failed to load refs.");

    init_display();

    if pager_mode {
        request = open_pager_mode(request);
    }

    if let Some(script) = getenv("TIG_SCRIPT") {
        let script_command = argv!["script", script];

        run_prompt_command(None, &script_command);
    }

    while view_driver(display()[current_view()], request) {
        let view = display()[current_view()].expect("no view is displayed");

        request = read_key_combo(view.keymap.expect("view keymap"));

        /* Some low-level request handling. This keeps access to
         * status_win restricted. */
        match request {
            REQ_UNKNOWN => {
                report!("Unknown key, press %s for help", get_view_key(view, REQ_VIEW_HELP));
                request = REQ_NONE;
            }
            REQ_PROMPT => request = open_prompt(view),
            _ => {}
        }
    }

    /* C: exit(EXIT_SUCCESS) */
    libc::EXIT_SUCCESS
}
