//! tig.c / tig.h — global constants, the view table definition and the program entry.

use crate::curses;

/// `TIG_VERSION` (see build.rs: `$TIG_VERSION` at build time or the upstream describe string).
pub const TIG_VERSION: &str = env!("TIG_VERSION");
/// `SYSCONFDIR` (see build.rs: `$SYSCONFDIR` at build time, default `$HOME/etc` like an
/// unconfigured upstream `make`).
pub const SYSCONFDIR: &str = env!("TIG_SYSCONFDIR");

pub const SIZEOF_STR: usize = 1024; /* Default string size. */
pub const SIZEOF_MED_STR: usize = 8192; /* Medium string size. */
pub const SIZEOF_REF: usize = 256; /* Size of symbolic or SHA1 ID. */
pub const SIZEOF_REV: usize = 41; /* Holds a SHA-1 and an ending NUL. */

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

pub const NULL_ID: &str = "0000000000000000000000000000000000000000";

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

/// C `usage(message)`: die with the message followed by the usage text.
pub fn usage(message: &[u8]) -> ! {
    todo!("usage")
}

/// C `main(argc, argv)`.  `argv` are the raw process arguments (including argv[0]).
/// Returns the process exit status.
pub fn main(argv: Vec<Vec<u8>>) -> i32 {
    todo!("main")
}
