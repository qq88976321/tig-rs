//! Text of any encoding that is shown: measured, cut, expanded and highlighted.
#![no_main]

use libfuzzer_sys::fuzz_target;
use tig::argv::{argv_from_string, argv_from_string_no_quotes, Argv};
use tig::highlight::ChangedLines;
use tig::line::{LINE_DEFAULT, LINE_DIFF_ADD, LINE_DIFF_DEL};
use tig::line_editor::{EditCommand::*, LineEditor};
use tig::string::{string_expand, string_expand_at, utf8_length};
use tig::syntax::SyntaxHighlighter;

fuzz_target!(|data: &[u8]| {
    let [options, text @ ..] = data else { return };
    let tab_size = 1 + (options & 0x0f) as i32;
    let max_width = 1 + (options >> 4) as usize * 5;

    for reserve in [false, true] {
        for skip in [0, 3] {
            let (mut start, mut width, mut trimmed) = (0, 0, 0);
            let length = utf8_length(text, &mut start, skip, &mut width, max_width, &mut trimmed, reserve, tab_size);
            assert!(start + length <= text.len());
            assert!(width as usize <= max_width);
        }
    }

    let limit = max_width + 1;
    let (mut expanded, mut column) = (Vec::new(), 0);
    assert!(string_expand(&mut expanded, limit, text, tab_size) <= text.len());
    assert!(expanded.len() < limit);
    assert!(string_expand_at(&mut expanded, limit, text, tab_size, &mut column) <= text.len());
    assert!(expanded.len() < limit);

    argv_from_string(&mut Argv::default(), text);
    argv_from_string_no_quotes(&mut Argv::default(), text);

    let mut changes = ChangedLines::default();
    let mut collected = Vec::new();
    for line in text.split(|&c| c == b'\n') {
        if changes.collect(line) {
            collected.push(line.to_vec());
            continue;
        }
        let taken = changes.take();
        assert_eq!(taken.len(), collected.len());
        for (index, (line, highlight)) in taken.into_iter().enumerate() {
            assert_eq!(line, collected[index]);
            if let Some(range) = highlight {
                assert!(range.start <= range.end && range.end <= line.len());
            }
        }
        collected.clear();
    }

    let commands = [
        MoveLeft, MoveRight, MoveWordLeft, MoveWordRight, MoveToStart, MoveToEnd, DeleteLeft, DeleteRight, KillArgumentLeft,
        KillWordLeft, KillWordRight, KillToStart, KillToEnd, Yank,
    ];
    let mut editor = LineEditor::default();
    editor.set_text(text.to_vec());
    for &c in text.iter().take(32) {
        match commands.get(c as usize % (commands.len() + 1)) {
            Some(command) => editor.apply(*command),
            None => editor.insert(&[c]),
        }
        let (_, column) = editor.visible_text(max_width as i32);
        assert!((0..=max_width as i32).contains(&column));
    }

    for extension in ["rs", "c", "py", "ts", "sh", "yml"] {
        let mut syntax = SyntaxHighlighter::new(true);
        syntax.set_old_path(format!("--- a/file.{extension}").as_bytes());
        syntax.set_new_path(format!("+++ b/file.{extension}").as_bytes());
        for line in text.split(|&c| c == b'\n') {
            let type_ = match line.first() {
                Some(b'+') => LINE_DIFF_ADD,
                Some(b'-') => LINE_DIFF_DEL,
                _ => LINE_DEFAULT,
            };
            let hidden = (options & 1) as usize;
            let changed = 1.min(line.len())..max_width.clamp(1.min(line.len()), line.len());
            if let Some(cells) = syntax.line_cells(line, hidden, type_, Some(changed)) {
                assert_eq!(cells.iter().map(|cell| cell.length as usize).sum::<usize>(), line.len() - hidden);
            }
        }
    }
});
