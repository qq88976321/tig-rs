//! A commit object and a mailmap, as the built-in history reader gets them from a repository.
#![no_main]

use gix_hash::ObjectId;
use libfuzzer_sys::fuzz_target;
use tig::history_reader::commit;
use tig::history_reader::mailmap::Mailmap;

/// Between the mailmap and the commit.
const SEPARATOR: &[u8] = b"\n====\n";

fuzz_target!(|data: &[u8]| {
    let (mailmap_text, object) = match data.windows(SEPARATOR.len()).position(|window| window == SEPARATOR) {
        Some(at) => (&data[..at], &data[at + SEPARATOR.len()..]),
        None => (&b""[..], data),
    };
    let mut mailmap = Mailmap::default();
    mailmap.add(mailmap_text);

    let id = ObjectId::null(gix_hash::Kind::Sha1);
    let mut record = Vec::new();
    let is_formatted = commit::format(&mut record, id, object, &mailmap);
    let parsed = commit::parse(object);
    assert_eq!(is_formatted, parsed.is_some());

    let Some(parsed) = parsed else {
        let _ = commit::parse_parents(object);
        return;
    };
    // The history is followed with the one function and shown with the other.
    let parents: Vec<String> = commit::parse_parents(object).expect("a commit that is shown can be followed").iter().map(|id| id.to_string()).collect();
    assert!(parents.iter().map(String::as_bytes).eq(parsed.parents.iter().copied()));

    // The main view splits the output at these: a commit must not be able to forge another one.
    assert!(record.ends_with(b"\0\x03"));
    assert_eq!(record.iter().filter(|&&c| c == 0).count(), 4);
    assert!(!record.contains(&b'\n'));
});
