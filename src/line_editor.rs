// Written for tig-rs by qq88976321, 2026-12-27.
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

//! Editing one line of text, for the prompts: the keys do what they do in readline(3) by
//! default.  This is only about the text; `prompt.rs` reads the keys and draws the line.

use crate::string::{utf8_width, utf8proc_iterate, BString};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCommand {
    MoveLeft,
    MoveRight,
    MoveWordLeft,
    MoveWordRight,
    MoveToStart,
    MoveToEnd,
    DeleteLeft,
    DeleteRight,
    /// Back to the previous space, as opposed to `KillWordLeft`, which also stops at
    /// punctuation.
    KillArgumentLeft,
    KillWordLeft,
    KillWordRight,
    KillToStart,
    KillToEnd,
    /// Insert what was killed last.
    Yank,
}
use EditCommand::*;

#[derive(Debug, Default)]
pub struct LineEditor {
    text: BString,
    /// Byte offset of the character that the cursor is on.
    cursor: usize,
    killed: BString,
    /// Kills directly after each other are put together.
    continues_kill: bool,
    /// Byte offset of the first character that is shown, if the text is too long.
    first_shown: usize,
}

fn is_word_byte(c: &u8) -> bool {
    c.is_ascii_alphanumeric() || *c >= 0x80
}

fn is_space(c: &u8) -> bool {
    c.is_ascii_whitespace()
}

/// The length of the first character of `text`.  A byte that is not UTF-8 is a character of its
/// own, as it is for `utf8_width()`.
fn char_length(text: &[u8]) -> usize {
    match utf8proc_iterate(text) {
        (length, unicode) if unicode >= 0 => length as usize,
        _ => 1.min(text.len()),
    }
}

/// The length of the last character of `text`.
fn last_char_length(text: &[u8]) -> usize {
    let start = text.iter().rposition(|c| c & 0xc0 != 0x80).unwrap_or(0);

    if start + char_length(&text[start..]) == text.len() { text.len() - start } else { 1.min(text.len()) }
}

/// Where the last run of bytes that `is_part` accepts starts, whatever comes behind it.
fn start_of_last_run(text: &[u8], is_part: impl Fn(&u8) -> bool) -> usize {
    let end = text.iter().rposition(&is_part).map_or(0, |last| last + 1);

    text[..end].iter().rposition(|c| !is_part(c)).map_or(0, |before| before + 1)
}

fn end_of_first_run(text: &[u8], is_part: impl Fn(&u8) -> bool) -> usize {
    let start = text.iter().position(&is_part).unwrap_or(text.len());

    text[start..].iter().position(|c| !is_part(c)).map_or(text.len(), |length| start + length)
}

impl LineEditor {
    pub fn text(&self) -> &[u8] {
        &self.text
    }

    pub fn into_text(self) -> BString {
        self.text
    }

    /// Replace the text, with the cursor behind it.
    pub fn set_text(&mut self, text: BString) {
        self.cursor = text.len();
        self.text = text;
        self.first_shown = 0;
        self.continues_kill = false;
    }

    pub fn insert(&mut self, text: &[u8]) {
        self.text.splice(self.cursor..self.cursor, text.iter().copied());
        self.cursor += text.len();
        self.continues_kill = false;
    }

    pub fn apply(&mut self, command: EditCommand) {
        let (before, after) = self.text.split_at(self.cursor);
        let left = self.cursor - last_char_length(before);
        let right = self.cursor + char_length(after);
        let word_left = start_of_last_run(before, is_word_byte);
        let word_right = self.cursor + end_of_first_run(after, is_word_byte);
        let argument_left = start_of_last_run(before, |c| !is_space(c));
        let end = self.text.len();

        match command {
            MoveLeft => self.move_to(left),
            MoveRight => self.move_to(right),
            MoveWordLeft => self.move_to(word_left),
            MoveWordRight => self.move_to(word_right),
            MoveToStart => self.move_to(0),
            MoveToEnd => self.move_to(end),
            DeleteLeft => self.delete(left..self.cursor),
            DeleteRight => self.delete(self.cursor..right),
            KillArgumentLeft => self.kill(argument_left..self.cursor),
            KillWordLeft => self.kill(word_left..self.cursor),
            KillWordRight => self.kill(self.cursor..word_right),
            KillToStart => self.kill(0..self.cursor),
            KillToEnd => self.kill(self.cursor..end),
            Yank => {
                let killed = self.killed.clone();

                self.insert(&killed);
            }
        }
    }

    fn move_to(&mut self, cursor: usize) {
        self.cursor = cursor;
        self.continues_kill = false;
    }

    fn delete(&mut self, range: Range<usize>) {
        self.move_to(range.start);
        self.text.drain(range);
    }

    fn kill(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }

        let is_left_of_cursor = range.start < self.cursor;
        let continues_kill = self.continues_kill;
        let killed = self.text[range.clone()].to_vec();

        self.delete(range);
        if !continues_kill {
            self.killed = killed;
        } else if is_left_of_cursor {
            self.killed.splice(0..0, killed);
        } else {
            self.killed.extend(killed);
        }
        self.continues_kill = true;
    }

    /// The part of the text to show in `width` columns, and the column of the cursor in it.
    pub fn visible_text(&mut self, width: i32) -> (&[u8], i32) {
        self.first_shown = self.first_shown.min(self.cursor);
        while self.first_shown < self.cursor && utf8_width(&self.text[self.first_shown..self.cursor]) >= width {
            self.first_shown += char_length(&self.text[self.first_shown..self.cursor]);
        }
        /* Do not leave space unused behind text that got shorter. */
        while self.first_shown > 0 {
            let previous = self.first_shown - last_char_length(&self.text[..self.first_shown]);

            if utf8_width(&self.text[previous..]) >= width {
                break;
            }
            self.first_shown = previous;
        }

        let cursor_column = utf8_width(&self.text[self.first_shown..self.cursor]);
        let mut end = self.cursor;
        while end < self.text.len() {
            let next = end + char_length(&self.text[end..]);

            if utf8_width(&self.text[self.first_shown..next]) > width {
                break;
            }
            end = next;
        }
        (&self.text[self.first_shown..end], cursor_column)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An editor for `text`, in which `|` is the cursor.
    fn editor(text: &str) -> LineEditor {
        let (before, after) = text.split_once('|').unwrap();
        let mut editor = LineEditor::default();

        editor.set_text(format!("{before}{after}").into_bytes());
        editor.cursor = before.len();
        editor
    }

    fn state(editor: &LineEditor) -> String {
        let (before, after) = editor.text.split_at(editor.cursor);

        format!("{}|{}", String::from_utf8_lossy(before), String::from_utf8_lossy(after))
    }

    fn after(text: &str, commands: &[EditCommand]) -> String {
        let mut editor = editor(text);

        commands.iter().for_each(|command| editor.apply(*command));
        state(&editor)
    }

    #[test]
    fn moving() {
        assert_eq!(after("a字|b", &[MoveLeft]), "a|字b");
        assert_eq!(after("a|字b", &[MoveRight]), "a字|b");
        assert_eq!(after("|ab", &[MoveLeft, MoveWordLeft]), "|ab");
        assert_eq!(after("ab|", &[MoveRight, MoveWordRight]), "ab|");
        assert_eq!(after("set diff-view |", &[MoveWordLeft]), "set diff-|view ");
        assert_eq!(after("set| diff-view", &[MoveWordRight]), "set diff|-view");
        assert_eq!(after("ab|cd", &[MoveToStart]), "|abcd");
        assert_eq!(after("ab|cd", &[MoveToEnd]), "abcd|");
    }

    #[test]
    fn deleting() {
        assert_eq!(after("a字|b", &[DeleteLeft]), "a|b");
        assert_eq!(after("a|字b", &[DeleteRight]), "a|b");
        assert_eq!(after("|a", &[DeleteLeft]), "|a");
        assert_eq!(after("a|", &[DeleteRight]), "a|");
        assert_eq!(after("show diff-view  |x", &[KillArgumentLeft]), "show |x");
        assert_eq!(after("show diff-view|", &[KillWordLeft]), "show diff-|");
        assert_eq!(after("show| diff-view", &[KillWordRight]), "show|-view");
        assert_eq!(after("ab|cd", &[KillToStart]), "|cd");
        assert_eq!(after("ab|cd", &[KillToEnd]), "ab|");
        assert_eq!(after("|", &[DeleteLeft, DeleteRight, KillArgumentLeft, KillWordRight, KillToStart, KillToEnd, Yank]), "|");
    }

    #[test]
    fn yanking() {
        assert_eq!(after("ab|cd", &[KillToEnd, MoveToStart, Yank]), "cd|ab");
        /* Kills in a row belong together, in the order of the text. */
        assert_eq!(after("a b c|", &[KillArgumentLeft, KillArgumentLeft, Yank]), "a b c|");
        assert_eq!(after("a b| c", &[KillArgumentLeft, KillToEnd, MoveToStart, Yank]), "b c|a ");
        assert_eq!(after("a b|", &[KillArgumentLeft, MoveLeft, KillToStart, MoveToEnd, Yank]), " a|");
    }

    #[test]
    fn inserting() {
        let mut editor = editor("a|b");

        editor.insert("字".as_bytes());
        assert_eq!(state(&editor), "a字|b");
    }

    fn shown(editor: &mut LineEditor, width: i32) -> (String, i32) {
        let (text, column) = editor.visible_text(width);

        (String::from_utf8(text.to_vec()).unwrap(), column)
    }

    #[test]
    fn long_text_is_scrolled() {
        let mut editor = editor("0123456789|");

        assert_eq!(shown(&mut editor, 20), ("0123456789".into(), 10));
        assert_eq!(shown(&mut editor, 5), ("6789".into(), 4));
        editor.apply(MoveLeft);
        assert_eq!(shown(&mut editor, 5), ("6789".into(), 3));
        editor.apply(MoveToStart);
        assert_eq!(shown(&mut editor, 5), ("01234".into(), 0));
        editor.apply(MoveToEnd);
        shown(&mut editor, 5);
        editor.apply(DeleteLeft);
        assert_eq!(shown(&mut editor, 5), ("5678".into(), 4));
    }

    #[test]
    fn bytes_that_are_not_utf8_are_characters() {
        let mut editor = LineEditor::default();

        editor.set_text(b"\t\xe0\xff\xc5\xc5\xc5\x85b\xc5".to_vec());
        for width in [3, 1, 2] {
            assert!(editor.visible_text(width).1 < width);
        }
        editor.apply(DeleteLeft);
        editor.apply(DeleteLeft);
        editor.apply(DeleteLeft);
        assert_eq!(editor.text(), b"\t\xe0\xff\xc5\xc5");
        editor.apply(DeleteLeft);
        assert_eq!(editor.text(), b"\t\xe0\xff\xc5");
    }

    #[test]
    fn wide_characters_are_not_cut() {
        assert_eq!(shown(&mut editor("|字字字"), 5), ("字字".into(), 0));
        assert_eq!(shown(&mut editor("字字字|"), 5), ("字字".into(), 4));
        assert_eq!(shown(&mut editor("字|字"), 1), ("".into(), 0));
    }
}
