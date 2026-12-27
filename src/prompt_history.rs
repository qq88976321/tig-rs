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

//! What was entered at the prompts: for the up and down keys, and in a file for the next time.
//!
//! The file has one entry per line, behind a byte for its kind.  Several tig-rs can use it at
//! once: new entries are appended, and it is only rewritten, while it is locked, to remove old
//! ones.

use crate::options::opt;
use crate::string::{getenv, BString};
use crate::util::{xdg_directory, Global};
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryKind {
    Command,
    Search,
    /// The answers to `%(prompt)`, which can be about anything.  They are not saved.
    Argument,
}

const KINDS: usize = 3;

impl HistoryKind {
    fn marker(self) -> Option<u8> {
        match self {
            HistoryKind::Command => Some(b':'),
            HistoryKind::Search => Some(b'/'),
            HistoryKind::Argument => None,
        }
    }

    fn from_marker(marker: u8) -> Option<HistoryKind> {
        [HistoryKind::Command, HistoryKind::Search].into_iter().find(|kind| kind.marker() == Some(marker))
    }
}

/// The entries of each kind, the oldest first.
#[derive(Debug, Default, PartialEq, Eq)]
struct History {
    entries: [Vec<BString>; KINDS],
}

impl History {
    fn of(&self, kind: HistoryKind) -> &[BString] {
        &self.entries[kind as usize]
    }

    /// Returns false for text that is already the last entry.
    fn add(&mut self, kind: HistoryKind, text: &[u8]) -> bool {
        let entries = &mut self.entries[kind as usize];
        let is_new = entries.last().is_none_or(|last| last != text);

        if is_new {
            entries.push(text.to_vec());
        }
        is_new
    }

    fn parse(data: &[u8]) -> History {
        let mut history = History::default();

        for line in data.split(|&c| c == b'\n') {
            if let Some((&marker, text)) = line.split_first() {
                if let Some(kind) = HistoryKind::from_marker(marker).filter(|_| is_valid_entry(text)) {
                    history.add(kind, text);
                }
            }
        }
        history
    }

    /// Forget all but the last `size` entries of each kind.  Returns whether there were more.
    fn limit(&mut self, size: usize) -> bool {
        let mut is_changed = false;

        for entries in &mut self.entries {
            let surplus = entries.len().saturating_sub(size);

            entries.drain(..surplus);
            is_changed |= surplus > 0;
        }
        is_changed
    }

    fn to_file_content(&self) -> BString {
        let mut content = BString::new();

        for kind in [HistoryKind::Command, HistoryKind::Search] {
            for text in self.of(kind) {
                content.extend(file_line(kind, text));
            }
        }
        content
    }
}

/// Control characters would garble the prompt, or the file.
fn is_valid_entry(text: &[u8]) -> bool {
    !text.is_empty() && !text.iter().any(u8::is_ascii_control)
}

fn file_line(kind: HistoryKind, text: &[u8]) -> BString {
    let mut line: BString = kind.marker().into_iter().collect();

    line.extend_from_slice(text);
    line.push(b'\n');
    line
}

fn load(path: &Path, size: usize) -> io::Result<History> {
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    /* Never wait for a lock: the file may be on a network file system without a server. */
    let is_locked = file.try_lock().is_ok();
    let mut data = Vec::new();

    file.read_to_end(&mut data)?;
    let mut history = History::parse(&data);
    if history.limit(size) && is_locked {
        file.set_len(0)?;
        file.rewind()?;
        file.write_all(&history.to_file_content())?;
    }
    Ok(history)
}

fn open_for_appending(path: &Path) -> io::Result<File> {
    if let Some(directory) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(directory)?;
    }
    OpenOptions::new().append(true).create(true).mode(0o600).open(path)
}

fn append(path: &Path, kind: HistoryKind, text: &[u8]) -> io::Result<()> {
    let mut file = open_for_appending(path)?;
    let _ = file.try_lock();

    file.write_all(&file_line(kind, text))
}

/// The file to use, unless `history-size` turns it off.
fn history_file() -> Option<PathBuf> {
    let directory = xdg_directory(getenv("XDG_STATE_HOME"), getenv("HOME"), ".local/state")?;

    (opt().history_size > 0).then(|| directory.join("history"))
}

fn history() -> &'static mut History {
    static HISTORY: Global<Option<History>> = Global::new(None);

    HISTORY.get().get_or_insert_with(|| {
        /* There is no file the first time. */
        history_file().and_then(|path| load(&path, opt().history_size as usize).ok()).unwrap_or_default()
    })
}

/// Remember `text`.  That it cannot be saved is not worth a message in place of the result of
/// the command.
pub fn add_to_history(kind: HistoryKind, text: &[u8]) {
    if !is_valid_entry(text) || !history().add(kind, text) || kind.marker().is_none() {
        return;
    }
    if let Some(path) = history_file() {
        let _ = append(&path, kind, text);
    }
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
    use std::os::unix::fs::PermissionsExt;

    fn texts(history: &History, kind: HistoryKind) -> Vec<&str> {
        history.of(kind).iter().map(|text| std::str::from_utf8(text).unwrap()).collect()
    }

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
    fn files() {
        let directory = std::env::temp_dir().join(format!("tig-rs-history-{}", std::process::id()));
        let path = directory.join("new/history");

        assert!(load(&path, 10).is_err());
        for text in ["one", "two", "three"] {
            append(&path, HistoryKind::Command, text.as_bytes()).unwrap();
        }
        append(&path, HistoryKind::Search, b"/found").unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);

        let history = load(&path, 2).unwrap();
        assert_eq!(texts(&history, HistoryKind::Command), ["two", "three"]);
        assert_eq!(texts(&history, HistoryKind::Search), ["/found"]);
        assert_eq!(std::fs::read(&path).unwrap(), b":two\n:three\n//found\n");
        assert_eq!(load(&path, 10).unwrap(), history);

        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn unusable_lines_are_skipped() {
        let history = History::parse(b"\n:\nnot marked\n:a\x1b[2J\n:good\n:good\n/x");

        assert_eq!(texts(&history, HistoryKind::Command), ["good"]);
        assert_eq!(texts(&history, HistoryKind::Search), ["x"]);
    }
}
