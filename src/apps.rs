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

//! apps.c / apps.h — external helper applications (diff-highlight).

use crate::argv::Argv;
use crate::io::{io_read_buf, io_run, path_expand, path_search, Io, IO_RD, _PATH_DEFPATH};
use crate::string::{cstr, from_cstr, getenv, string_ncopy, string_ncopy_do, suffixcmp, BString};
use crate::tig::{SIZEOF_MED_STR, SIZEOF_STR};
use crate::util::Global;

/// `struct app_external`: command and extra environment (`NAME=value` strings).
#[derive(Clone, Debug, Default)]
pub struct AppExternal {
    /// C `const char *argv[SIZEOF_ARG]` (empty when the application was not found).
    pub argv: Argv,
    /// C `char * const env[SIZEOF_ARG]`.
    pub env: Vec<BString>,
}

/*
 * general
 */

/// C `app_oneline_buf(buf, bufsize, app, dir)`.
fn app_oneline_buf(buf: &mut BString, bufsize: usize, app: &AppExternal, dir: Option<&[u8]>) -> bool {
    let mut io = Io::new();

    io_run(&mut io, IO_RD, dir, &app.env, &app.argv) && io_read_buf(&mut io, buf, bufsize, false)
}

/*
 * git
 */

/// C `app_git_exec_path(path, path_len)`.
fn app_git_exec_path(path: &mut BString, path_len: usize) -> bool {
    static EXEC_PATH: Global<BString> = Global::new(Vec::new());
    let exec_path = EXEC_PATH.get();

    if exec_path.is_empty() {
        let app = AppExternal { argv: Argv::from_slice(&["git", "--exec-path"]), env: vec![b"GIT_CONFIG=/dev/null".to_vec()] };

        app_oneline_buf(exec_path, SIZEOF_STR, &app, None);
    }

    if exec_path.is_empty() {
        return false;
    }

    string_ncopy_do(path, path_len, exec_path);
    true
}

/*
 * diff-highlight
 */

/// C `app_diff_highlight_path_search(dest, destlen, query)`.
fn app_diff_highlight_path_search(dest: &mut BString, destlen: usize, query: &[u8]) -> bool {
    let query = cstr(query);
    let mut env_path = getenv("PATH");
    let mut env_path_plus = BString::new();
    let mut exec_path = BString::new();

    if query.is_empty() {
        return false;
    }

    if query.contains(&b'~') {
        return path_expand(dest, destlen, Some(query));
    }

    if query.contains(&b'/') {
        /* can only be interpreted as a fully qualified path */
        string_ncopy_do(dest, destlen, query);
        return true;
    }

    if env_path.map_or(true, |env_path| env_path.is_empty()) {
        env_path = Some(_PATH_DEFPATH.as_bytes());
    }
    let env_path = env_path.unwrap_or(b"");

    if app_git_exec_path(&mut exec_path, SIZEOF_STR) {
        string_format!(
            env_path_plus,
            SIZEOF_MED_STR,
            "%s:%s/%s:%s/%s:%s/%s:%s/%s",
            env_path,
            exec_path,
            "../../share/git-core/contrib/diff-highlight",
            exec_path,
            "../share/git-core/contrib/diff-highlight",
            exec_path,
            "../../share/git/contrib/diff-highlight",
            exec_path,
            "../share/git/contrib/diff-highlight"
        );
    } else {
        string_ncopy(&mut env_path_plus, SIZEOF_MED_STR, env_path);
    }

    if !path_search(dest, destlen, Some(query), Some(&env_path_plus), libc::X_OK)
        && query == b"diff-highlight"
        && !path_search(dest, destlen, Some(b"diff-highlight.perl"), Some(&env_path_plus), libc::R_OK)
    {
        return false;
    }

    true
}

/// C `dirname(path)` (the POSIX one from `<libgen.h>`, as used by apps.c).
fn dirname(path: &[u8]) -> BString {
    let mut buf = cstr(path).to_vec();

    buf.push(0);
    unsafe { from_cstr(libc::dirname(buf.as_mut_ptr() as *mut libc::c_char)).unwrap_or(b".").to_vec() }
}

/// `static struct app_external dhlt_app` of C `app_diff_highlight_load()`.
static DHLT_APP: Global<Option<AppExternal>> = Global::new(None);

/// C `app_diff_highlight_load(query)`: locate diff-highlight (searched once, then cached).
#[cold]
#[inline(never)]
pub fn app_diff_highlight_load(query: &[u8]) -> &'static AppExternal {
    static DID_SEARCH: Global<bool> = Global::new(false);
    let dhlt_app = DHLT_APP.get().get_or_insert_with(|| AppExternal { argv: Argv::new(), env: vec![b"GIT_CONFIG=/dev/null".to_vec()] });
    let mut dhlt_path = BString::new();
    let mut perl_path = BString::new();
    let mut perl_include = BString::new();
    let mut dhlt_dir = BString::new();

    if !*DID_SEARCH.get() && app_diff_highlight_path_search(&mut dhlt_path, SIZEOF_STR, query) && !dhlt_path.is_empty() {
        if suffixcmp(&dhlt_path, dhlt_path.len() as i32, b"/diff-highlight.perl") != 0 {
            let argv = dhlt_app.argv.vec();

            argv.clear();
            argv.push(dhlt_path);
        } else if path_search(&mut perl_path, SIZEOF_STR, Some(b"perl"), getenv("PATH"), libc::X_OK) {
            /* if the package manager failed to "make install" within the contrib dir, rescue via */
            /* perl -MDiffHighlight -I/path/containing /path/containing/diff-highlight.perl */
            string_ncopy(&mut dhlt_dir, SIZEOF_STR, &dhlt_path);
            string_format!(perl_include, SIZEOF_STR, "-I%s", dirname(&dhlt_dir));
            let argv = dhlt_app.argv.vec();

            argv.clear();
            argv.push(perl_path);
            argv.push(b"-MDiffHighlight".to_vec());
            argv.push(perl_include);
            argv.push(dhlt_path);
        }
    }
    *DID_SEARCH.get() = true;

    dhlt_app
}
