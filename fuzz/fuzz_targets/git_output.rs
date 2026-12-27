//! Lines of git's output, which contain what is in the repository: names, dates, and paths.
#![no_main]

use libfuzzer_sys::fuzz_target;
use tig::parse::*;
use tig::util::Time;

fuzz_target!(|data: &[u8]| {
    let mut commit = BlameCommit::default();
    let (mut author, mut committer) = (Vec::new(), Vec::new());

    for line in data.split(|&c| c == b'\n') {
        let mut ident = None;
        let mut time = Time::default();
        parse_author_line(line, Some(&mut ident), Some(&mut time));
        assert!(ident.is_some());
        parse_author_line(line, None, None);

        let mut blame_header = BlameHeader::default();
        parse_blame_header(&mut blame_header, line);
        let is_complete = parse_blame_info(&mut commit, &mut author, &mut committer, line);
        assert_eq!(is_complete, line.starts_with(b"filename "));
        assert!(commit.title.len() < 128);

        let mut header = ChunkHeader::default();
        let is_chunk = parse_chunk_header(&mut header, line);
        for (marker, position) in [(b'-', header.old.position), (b'+', header.new.position)] {
            let mut lineno = 0;
            assert_eq!(parse_chunk_lineno(&mut lineno, line, marker as i32), is_chunk);
            assert_eq!(lineno, if is_chunk { position } else { 0 });
        }
        parse_size(line);
        chunk_header_marker_length(line);
    }
});
