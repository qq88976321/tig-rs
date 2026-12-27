// Copyright (c) 2026 qq88976321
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

//! The built-in diff highlighter: finds the part of a changed line that differs between
//! its old and new version, for `diff-highlight = yes`.
//!
//! Written for tig-rs to behave like Git's contrib/diff-highlight, but not derived from its
//! code, which is licensed under the GPL version 2 only.

use crate::string::BString;
use std::ops::Range;

/// The value of the `diff-highlight` option that selects the built-in highlighter.
pub const BUILTIN: &[u8] = b"yes";

/// The length of the `-` or `+` in front of a diff line.
const SIGN_LENGTH: usize = 1;

/// Removed lines and the added lines replacing them, held back until all of them have been
/// read and can be compared.
#[derive(Debug, Default)]
pub struct ChangedLines {
    /// In the order of the diff, including `\ No newline at end of file` lines.
    lines: Vec<BString>,
    removed: usize,
    added: usize,
}

/// A line of the diff and the bytes of it to highlight.
pub type HighlightedLine = (BString, Option<Range<usize>>);

impl ChangedLines {
    /// Hold back `line` if it belongs to the change being collected or starts a new one.
    /// Otherwise the lines collected so far are complete and have to be taken first.
    /// Additions that do not replace anything are never held back.
    pub fn collect(&mut self, line: &[u8]) -> bool {
        match line.first() {
            Some(b'-') if self.added == 0 => self.removed += 1,
            Some(b'+') if self.removed > 0 => self.added += 1,
            Some(b'\\') if self.removed > 0 => {}
            _ => return false,
        }
        self.lines.push(line.to_vec());
        true
    }

    /// The collected lines, which are forgotten.  They are only compared when as many lines
    /// were added as removed: otherwise it is not known which of them belong together.
    pub fn take(&mut self) -> Vec<HighlightedLine> {
        let ChangedLines { lines, removed, added } = std::mem::take(self);
        let mut highlights = vec![None; lines.len()];

        if removed == added {
            let with_sign = |sign: u8| lines.iter().enumerate().filter(move |(_, line)| line[0] == sign);

            for ((old_index, old), (new_index, new)) in with_sign(b'-').zip(with_sign(b'+')) {
                if let Some((old_change, new_change)) = find_change(old, new) {
                    highlights[old_index] = Some(old_change);
                    highlights[new_index] = Some(new_change);
                }
            }
        }

        lines.into_iter().zip(highlights).collect()
    }
}

fn is_char_boundary(text: &[u8], index: usize) -> bool {
    text.get(index).is_none_or(|byte| byte & 0xc0 != 0x80)
}

fn is_blank(text: &[u8]) -> bool {
    text.iter().all(u8::is_ascii_whitespace)
}

/// The parts of two diff lines between what they have in common at the start and at the
/// end.  `None` when that is only white space: highlighting whole lines tells nothing.
fn find_change(old: &[u8], new: &[u8]) -> Option<(Range<usize>, Range<usize>)> {
    let (old_text, new_text) = (&old[SIGN_LENGTH..], &new[SIGN_LENGTH..]);

    let mut prefix = old_text.iter().zip(new_text).take_while(|(a, b)| a == b).count();
    /* Text that is not UTF-8 can start with what looks like the middle of a character. */
    while prefix > 0 && (!is_char_boundary(old_text, prefix) || !is_char_boundary(new_text, prefix)) {
        prefix -= 1;
    }

    let (old_rest, new_rest) = (&old_text[prefix..], &new_text[prefix..]);
    let mut suffix = old_rest.iter().rev().zip(new_rest.iter().rev()).take_while(|(a, b)| a == b).count();
    while !is_char_boundary(old_rest, old_rest.len() - suffix) {
        suffix -= 1;
    }

    if is_blank(&old_text[..prefix]) && is_blank(&old_rest[old_rest.len() - suffix..]) {
        return None;
    }

    let start = SIGN_LENGTH + prefix;
    Some((start..old.len() - suffix, start..new.len() - suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mark the highlighted parts of the lines of a hunk with brackets.
    fn highlight(hunk: &[&str]) -> Vec<String> {
        let mut changed = ChangedLines::default();
        let mut result = Vec::new();
        let mut take = |changed: &mut ChangedLines| {
            for (line, highlight) in changed.take() {
                let line = String::from_utf8(line).unwrap();

                result.push(match highlight {
                    Some(Range { start, end }) => format!("{}[{}]{}", &line[..start], &line[start..end], &line[end..]),
                    None => line,
                });
            }
        };

        for line in hunk {
            if !changed.collect(line.as_bytes()) {
                take(&mut changed);
                if !changed.collect(line.as_bytes()) {
                    changed.lines.push(line.as_bytes().to_vec());
                    take(&mut changed);
                }
            }
        }
        take(&mut changed);
        result
    }

    #[test]
    fn marks_the_part_that_differs() {
        assert_eq!(highlight(&[" a", "-the quick fox", "+the slow fox", " b"]), [" a", "-the [quick] fox", "+the [slow] fox", " b"]);
        assert_eq!(highlight(&["-f(a)", "+f(a, b)"]), ["-f(a[])", "+f(a[, b])"]);
        assert_eq!(highlight(&["-aa", "+aaa"]), ["-aa[]", "+aa[a]"]);
    }

    #[test]
    fn pairs_lines_in_order() {
        assert_eq!(highlight(&["-a 1", "-b 1", "+a 2", "+b 2"]), ["-a [1]", "-b [1]", "+a [2]", "+b [2]"]);
        assert_eq!(highlight(&["-a 1", "+a 2", "-b 1", "+b 2"]), ["-a [1]", "+a [2]", "-b [1]", "+b [2]"]);
    }

    #[test]
    fn leaves_other_lines_alone() {
        for hunk in [
            /* Nothing in common but white space. */
            &["-  old", "+  new"][..],
            /* Unclear which lines belong together. */
            &["-a 1", "-b 1", "+a 2"],
            &["+a 1", "+a 2"],
            &["-a 1", " a", "+a 2"],
            &["-", "+"],
        ] {
            assert_eq!(highlight(hunk), hunk);
        }
    }

    #[test]
    fn takes_text_that_is_not_utf8() {
        let mut changed = ChangedLines::default();

        assert!(changed.collect(b"-\xa7 1 alt") && changed.collect(b"+\xb6 2 alt"));
        assert_eq!(changed.take(), [(b"-\xa7 1 alt".to_vec(), Some(1..4)), (b"+\xb6 2 alt".to_vec(), Some(1..4))]);

        assert!(changed.collect(b"-\xa7 alt") && changed.collect(b"+a alt"));
        assert_eq!(changed.take(), [(b"-\xa7 alt".to_vec(), Some(1..2)), (b"+a alt".to_vec(), Some(1..2))]);
    }

    #[test]
    fn sees_through_missing_newlines() {
        let marker = "\\ No newline at end of file";

        assert_eq!(highlight(&["-a 1", marker, "+a 2", marker]), ["-a [1]", marker, "+a [2]", marker]);
    }

    #[test]
    fn does_not_split_characters() {
        /* U+4E2D and U+4E2E share their first two bytes, U+4E2D and U+512D the last one. */
        assert_eq!(highlight(&["-x中", "+x丮"]), ["-x[中]", "+x[丮]"]);
        assert_eq!(highlight(&["-中x", "+儭x"]), ["-[中]x", "+[儭]x"]);
    }
}
