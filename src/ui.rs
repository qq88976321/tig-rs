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

//! ui.c / ui.h — the file finder.

use crate::curses::*;
use crate::display::redraw_display;
use crate::io::{io_done, io_error, io_get, io_run, Io, IO_RD};
use crate::keys::{get_keybinding, get_keymap, key_to_value, Key, KeymapRef};
use crate::line::{get_line_attr, LINE_CURSOR, LINE_DEFAULT, LINE_TITLE_FOCUS};
use crate::parse::get_path;
use crate::prompt::{prompt_default_handler, read_prompt_incremental, Input, InputStatus, INPUT_CANCEL, INPUT_DELETE, INPUT_OK, INPUT_SKIP};
use crate::repo::repo;
use crate::request::{REQ_BACK, REQ_FIND_NEXT, REQ_FIND_PREV, REQ_PARENT, REQ_VIEW_CLOSE, REQ_VIEW_CLOSE_NO_QUIT};
use crate::string::{cstr, string_rev_is_null, strstr, BString};
use crate::view::Position;

/// `struct file_finder_line`.  The text lives in the finder's text arena (C: `char text[1]`
/// flexible member of a per-file allocation).
#[derive(Clone, Copy)]
struct FileFinderLine {
    matches: usize,
    /// Offset and length of the file name in `FileFinder::text`.
    text: u32,
    textlen: u32,
}

/// `struct file_finder`.
struct FileFinder {
    win: *mut WINDOW,
    height: i32,
    width: i32,

    /// All file names, back to back.
    text: Vec<u8>,
    /// `struct file_finder_line **file`: every file of the tree.
    file: Vec<FileFinderLine>,

    /// `struct file_finder_line **line` + `lines`: indices into `file` of the files that
    /// match the search (C: NULL terminated pointer array).
    line: Vec<u32>,
    pos: Position,

    keymap: Option<KeymapRef>,
    /// `const char **search` + `searchlen`: the typed keys.
    search: Vec<BString>,
}

impl FileFinder {
    #[inline]
    fn lines(&self) -> usize {
        self.line.len()
    }

    #[inline]
    fn line_text(&self, file: u32) -> &[u8] {
        let line = &self.file[file as usize];

        &self.text[line.text as usize..(line.text + line.textlen) as usize]
    }
}

fn file_finder_read(finder: &mut FileFinder, commit: &[u8]) -> bool {
    let tree: &[u8] = if string_rev_is_null(commit) { b"HEAD" } else { commit };
    let ls_tree_files_argv = argv!["git", "ls-tree", "-z", "-r", "--name-only", "--full-name", tree];
    let mut io = Io::new();
    let mut ok = true;
    let exec_dir = repo().exec_dir.clone();

    if !io_run(&mut io, IO_RD, Some(&exec_dir), &[], &ls_tree_files_argv) {
        return false;
    }

    while let Some(buf) = io_get(&mut io, 0, true) {
        /* strncpy(finder->file[files]->text, buf.data, buf.size) */
        let name = cstr(buf);

        if finder.text.len() + name.len() > u32::MAX as usize {
            ok = false;
            break;
        }

        finder.file.push(FileFinderLine { matches: 0, text: finder.text.len() as u32, textlen: name.len() as u32 });
        finder.text.extend_from_slice(name);
    }

    if io_error(&io) != 0 {
        ok = false;
    }
    finder.line.reserve_exact(finder.file.len());
    io_done(&mut io);
    ok
}

fn file_finder_done(finder: &mut FileFinder) {
    finder.line = Vec::new();
    finder.file = Vec::new();
    finder.text = Vec::new();

    if !finder.win.is_null() {
        delwin(finder.win);
        finder.win = std::ptr::null_mut();
    }
}

fn file_finder_move(finder: &mut FileFinder, direction: i32) {
    let lines = finder.lines();
    let height = finder.height as i64 as usize;

    if direction < 0 && finder.pos.lineno <= direction.unsigned_abs() as usize {
        finder.pos.lineno = 0;
    } else {
        finder.pos.lineno = finder.pos.lineno.wrapping_add(direction as isize as usize);
    }

    if finder.pos.lineno >= lines {
        finder.pos.lineno = if lines > 0 { lines - 1 } else { 0 };
    }

    if finder.pos.offset.wrapping_add(height) <= finder.pos.lineno {
        finder.pos.offset = finder.pos.lineno.wrapping_sub((finder.height / 2) as i64 as usize);
    }

    if finder.pos.offset > finder.pos.lineno {
        finder.pos.offset = finder.pos.lineno;
    }

    if lines <= height {
        finder.pos.offset = 0;
    }
}

fn file_finder_draw_line(finder: &FileFinder, file: u32) {
    let mut text = finder.line_text(file);

    for search in &finder.search {
        if text.is_empty() {
            break;
        }
        let Some(pos) = strstr(text, search) else { break };

        if pos > 0 {
            waddnstr(finder.win, text, pos as i32);
        }
        wattron(finder.win, A_STANDOUT);
        waddnstr(finder.win, &text[pos..], 1);
        wattroff(finder.win, A_STANDOUT);
        text = &text[pos + 1..];
    }

    if !text.is_empty() {
        waddstr(finder.win, text);
    }
}

fn file_finder_draw(finder: &FileFinder) {
    let pos = &finder.pos;
    let current_line: Option<u32> = finder.line.get(pos.lineno).copied();
    let mut column = 0;

    wbkgdset(finder.win, get_line_attr(None, LINE_DEFAULT));
    werase(finder.win);

    for &line in finder.line.iter().skip(pos.offset) {
        if column >= finder.height - 1 {
            break;
        }

        if finder.search.len() != finder.file[line as usize].matches {
            continue;
        }

        wmove(finder.win, column, 0);
        column += 1;
        if Some(line) == current_line {
            wbkgdset(finder.win, get_line_attr(None, LINE_CURSOR));
        }
        file_finder_draw_line(finder, line);
        if Some(line) == current_line {
            wclrtoeol(finder.win);
            wbkgdset(finder.win, get_line_attr(None, LINE_DEFAULT));
        }
    }

    wmove(finder.win, finder.height - 1, 0);
    wbkgdset(finder.win, get_line_attr(None, LINE_TITLE_FOCUS));
    waddstr(finder.win, &bformat!("[finder] file %lu of %zu", pos.lineno.wrapping_add(1), finder.lines()));
    wclrtoeol(finder.win);
    wrefresh(finder.win);
}

fn file_finder_line_matches(text: &[u8], search: &[BString]) -> usize {
    let mut text = text;
    let mut matches = 0;

    for search in search {
        if text.is_empty() {
            break;
        }
        let Some(pos) = strstr(text, search) else { break };

        text = &text[pos + cstr(search).len()..];
        matches += 1;
    }

    matches
}

fn file_finder_update(finder: &mut FileFinder) {
    let mut current: Option<u32> = finder.line.get(finder.pos.lineno).copied();
    let mut new_lineno = 0;
    let searchlen = finder.search.len();

    finder.line.clear();

    for i in 0..finder.file.len() {
        if Some(i as u32) == current {
            current = None;
        }

        if finder.file[i].matches + 1 < searchlen {
            continue;
        }

        if finder.file[i].matches >= searchlen {
            finder.file[i].matches = searchlen;
        } else {
            let line = finder.file[i];
            let text = &finder.text[line.text as usize..(line.text + line.textlen) as usize];
            let matches = file_finder_line_matches(text, &finder.search);

            finder.file[i].matches = matches;
            if matches < searchlen {
                continue;
            }
        }

        if current.is_some() {
            new_lineno += 1;
        }

        finder.line.push(i as u32);
    }

    finder.pos.lineno = new_lineno;
}

fn file_finder_input_handler(finder: &mut FileFinder, input: &mut Input, key: &Key) -> InputStatus {
    let status = prompt_default_handler(input, key);

    if status == INPUT_DELETE {
        finder.search.pop();
        file_finder_update(finder);
        file_finder_move(finder, 0);
        file_finder_draw(finder);
        return status;
    }

    if status != INPUT_SKIP {
        return status;
    }

    let request = get_keybinding(finder.keymap.expect("search keymap"), std::slice::from_ref(key), None);

    if request == REQ_FIND_PREV {
        file_finder_move(finder, -1);
        file_finder_draw(finder);
        INPUT_SKIP
    } else if request == REQ_FIND_NEXT {
        file_finder_move(finder, 1);
        file_finder_draw(finder);
        INPUT_SKIP
    } else if request == REQ_BACK || request == REQ_PARENT || request == REQ_VIEW_CLOSE || request == REQ_VIEW_CLOSE_NO_QUIT {
        INPUT_CANCEL
    } else {
        if key_to_value(key) == 0 {
            /* argv_append(&finder->search, key->data.bytes): an empty argument is only
             * stored as the first one. */
            let bytes = key.bytes();

            if !bytes.is_empty() || finder.search.is_empty() {
                finder.search.push(bytes.to_vec());
            }
            file_finder_update(finder);
            file_finder_move(finder, 0);
            file_finder_draw(finder);
            return INPUT_OK;
        }

        /* Catch all non-multibyte keys. */
        INPUT_SKIP
    }
}

/// C `open_file_finder(commit)`: let the user pick a file of `commit`; `None` when
/// cancelled.
pub fn open_file_finder(commit: &[u8]) -> Option<BString> {
    let mut finder = FileFinder {
        win: std::ptr::null_mut(),
        height: 0,
        width: 0,
        text: Vec::new(),
        file: Vec::new(),
        line: Vec::new(),
        pos: Position::new(),
        keymap: None,
        search: Vec::new(),
    };
    let mut file: Option<BString> = None;

    if !file_finder_read(&mut finder, commit) {
        file_finder_done(&mut finder);
        return None;
    }

    (finder.height, finder.width) = getmaxyx(stdscr());
    finder.height -= 1;
    finder.win = newwin(finder.height, finder.width, 0, 0);
    if finder.win.is_null() {
        file_finder_done(&mut finder);
        return None;
    }

    finder.keymap = get_keymap(b"search");
    file_finder_update(&mut finder);
    file_finder_draw(&finder);

    let selected = {
        let mut handler = |input: &mut Input, key: &Key| file_finder_input_handler(&mut finder, input, key);

        read_prompt_incremental(b"Find file: ", false, true, &mut handler).is_some()
    };

    if selected && finder.pos.lineno < finder.lines() {
        file = Some(get_path(finder.line_text(finder.line[finder.pos.lineno])).to_vec());
    }

    file_finder_done(&mut finder);
    redraw_display(true);
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dump(mut out: &mut Vec<u8>, finder: &FileFinder, op: &[u8]) {
        bwrite!(out, "%s: lines=%zu lineno=%lu offset=%lu searchlen=%zu\n", op, finder.lines(), finder.pos.lineno, finder.pos.offset, finder.search.len());
        for &line in &finder.line {
            bwrite!(out, "  %zu %s\n", finder.file[line as usize].matches, finder.line_text(line));
        }
    }

    /// Replays an operation script through the finder logic and compares the state after
    /// every step with the trace of the C functions (generated by a driver that includes
    /// upstream `src/ui.c`).
    #[test]
    fn file_finder_logic_matches_c() {
        let ops = include_bytes!("../tests/fixtures/ui/finder_ops.txt");
        let expected = include_bytes!("../tests/fixtures/ui/finder_expected.txt");
        let mut finder = FileFinder {
            win: std::ptr::null_mut(),
            height: 5,
            width: 0,
            text: Vec::new(),
            file: Vec::new(),
            line: Vec::new(),
            pos: Position::new(),
            keymap: None,
            search: Vec::new(),
        };
        let mut out = Vec::new();

        for op in ops.split(|&c| c == b'\n') {
            let arg = op.get(2..).unwrap_or(b"");

            match op.first() {
                Some(b'F') => {
                    finder.file.push(FileFinderLine { matches: 0, text: finder.text.len() as u32, textlen: arg.len() as u32 });
                    finder.text.extend_from_slice(arg);
                }
                Some(b'S') => {
                    file_finder_update(&mut finder);
                    dump(&mut out, &finder, op);
                }
                Some(b'H') => finder.height = crate::string::atoi(arg),
                Some(b'K') => {
                    finder.search.push(arg.to_vec());
                    file_finder_update(&mut finder);
                    file_finder_move(&mut finder, 0);
                    dump(&mut out, &finder, op);
                }
                Some(b'D') => {
                    finder.search.pop();
                    file_finder_update(&mut finder);
                    file_finder_move(&mut finder, 0);
                    dump(&mut out, &finder, op);
                }
                Some(b'M') => {
                    file_finder_move(&mut finder, crate::string::atoi(arg));
                    dump(&mut out, &finder, op);
                }
                _ => {}
            }
        }

        assert!(out == expected, "file finder trace differs from the C trace");
    }
}
