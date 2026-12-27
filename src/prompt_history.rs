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

//! What was entered at the prompts, for the up and down keys.

use crate::string::BString;
use crate::util::Global;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryKind {
    Command,
    Search,
    /// The answers to `%(prompt)`, which can be about anything.
    Argument,
}

const KINDS: usize = 3;

/// The entries of each kind, the oldest first.
#[derive(Debug, Default)]
struct History {
    entries: [Vec<BString>; KINDS],
}

impl History {
    fn of(&self, kind: HistoryKind) -> &[BString] {
        &self.entries[kind as usize]
    }

    /// Entering the same again does not add another entry.
    fn add(&mut self, kind: HistoryKind, text: &[u8]) {
        let entries = &mut self.entries[kind as usize];

        if !text.is_empty() && entries.last().is_none_or(|last| last != text) {
            entries.push(text.to_vec());
        }
    }
}

fn history() -> &'static mut History {
    static HISTORY: Global<Option<History>> = Global::new(None);

    HISTORY.get().get_or_insert_default()
}

pub fn add_to_history(kind: HistoryKind, text: &[u8]) {
    history().add(kind, text);
}

/// The way through the history while a line is entered.
pub struct HistoryPosition {
    kind: HistoryKind,
    /// How many entries back; 0 is the line that is being entered.
    age: usize,
    /// That line, while an entry is shown in its place.
    draft: BString,
}

impl HistoryPosition {
    pub fn new(kind: HistoryKind) -> HistoryPosition {
        HistoryPosition { kind, age: 0, draft: BString::new() }
    }

    /// The entry before the one that is shown, `text` being the current line.
    pub fn older(&mut self, text: &[u8]) -> Option<BString> {
        self.older_of(history().of(self.kind), text)
    }

    pub fn newer(&mut self) -> Option<BString> {
        self.newer_of(history().of(self.kind))
    }

    fn older_of(&mut self, entries: &[BString], text: &[u8]) -> Option<BString> {
        let index = entries.len().checked_sub(self.age + 1)?;

        if self.age == 0 {
            self.draft = text.to_vec();
        }
        self.age += 1;
        Some(entries[index].clone())
    }

    fn newer_of(&mut self, entries: &[BString]) -> Option<BString> {
        self.age = self.age.checked_sub(1)?;
        if self.age == 0 {
            return Some(std::mem::take(&mut self.draft));
        }
        Some(entries[entries.len() - self.age].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsing_keeps_the_draft() {
        let entries = [b"one".to_vec(), b"two".to_vec()];
        let mut position = HistoryPosition::new(HistoryKind::Command);

        assert_eq!(position.newer_of(&entries), None);
        assert_eq!(position.older_of(&entries, b"draft").unwrap(), b"two");
        assert_eq!(position.older_of(&entries, b"two, edited").unwrap(), b"one");
        assert_eq!(position.older_of(&entries, b"one"), None);
        assert_eq!(position.newer_of(&entries).unwrap(), b"two");
        assert_eq!(position.newer_of(&entries).unwrap(), b"draft");
        assert_eq!(position.newer_of(&entries), None);
        assert_eq!(position.older_of(&[], b""), None);
    }

    #[test]
    fn repeated_and_empty_lines_are_not_added() {
        let mut history = History::default();

        for text in ["one", "one", "", "two", "one"] {
            history.add(HistoryKind::Search, text.as_bytes());
        }
        assert_eq!(history.of(HistoryKind::Search), [&b"one"[..], b"two", b"one"]);
        assert!(history.of(HistoryKind::Command).is_empty());
    }
}
