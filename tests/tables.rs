//! Compares the generated/hand-written data tables of the skeleton with a dump of the same
//! tables produced by a C program compiled against the upstream headers and objects
//! (`tests/c_tables.txt`, `tests/c_builtin_config.txt`).

use std::fmt::Write;

use tig::argv::argv_env;
use tig::line::{LINE_INFO, LINE_NONE};
use tig::options::{column_option_info, option_info_table, ViewColumnOptions, BUILTIN_CONFIG};
use tig::request::{foreach_request, REQ_NONE, REQ_OFFSET, REQ_RUN_REQUESTS, REQ_UNKNOWN};
use tig::types::*;
use tig::view::*;
use tig::watch::{WATCH_INDEX, WATCH_REFS};

fn dump_argv(out: &mut String, name: &str, argv: &[&[u8]]) {
    write!(out, "git {name}:").unwrap();
    for arg in argv {
        write!(out, " [{}]", std::str::from_utf8(arg).unwrap()).unwrap();
    }
    out.push('\n');
}

#[test]
fn tables_match_c() {
    let mut out = String::new();

    for name in [
        "author", "commit_order", "date", "file_size", "filename", "graphic", "graph_display", "ignore_case",
        "ignore_space", "vertical_split", "view_column_type", "reference_type", "refresh_mode", "status_label",
    ] {
        let map = find_enum_map(name.as_bytes()).unwrap();
        write!(out, "enum {} {}:", name, map.size()).unwrap();
        for entry in map.entries {
            write!(out, " {}={}({})", entry.name, entry.value, entry.namelen).unwrap();
        }
        out.push('\n');
    }

    foreach_request(&mut |info, group| {
        writeln!(out, "req {}|{}|{}|{}", info.request.0, info.name, info.help, group).unwrap();
        true
    });
    writeln!(out, "req consts {} {} {} {}", REQ_UNKNOWN.0, REQ_OFFSET.0, REQ_NONE.0, REQ_RUN_REQUESTS.0).unwrap();

    for (index, (name, line)) in LINE_INFO.iter().enumerate() {
        writeln!(out, "rule {}|{}|{}", index, name, std::str::from_utf8(line).unwrap()).unwrap();
    }
    writeln!(out, "LINE_NONE {}", LINE_NONE.0).unwrap();

    for option in option_info_table() {
        assert_eq!(option.namelen, option.name.len());
        assert!(!option.seen);
        writeln!(out, "opt {}|{}|{}", option.name, option.type_, option.flags.bits()).unwrap();
    }

    for entry in VIEW_COLUMN_TYPE_MAP.entries {
        let type_ = ViewColumnType::from_i32(entry.value);
        let mut opts = ViewColumnOptions::default();
        let (name, options) = column_option_info(type_, &mut opts);
        write!(out, "col {} {}:", name, type_ as i32).unwrap();
        for option in options {
            write!(out, " {}|{}|{}", option.name, option.type_, option.flags.bits()).unwrap();
        }
        out.push('\n');
    }

    for (index, view) in foreach_view().enumerate() {
        let ops = view.ops;
        let id = match ops.id {
            OpsId::None => "",
            OpsId::Head => "head",
            OpsId::Commit => "commit",
            OpsId::Blob => "blob",
            OpsId::Status => "status",
        };
        assert_eq!(view.name, tig::tig::VIEW_INFO[index].1);
        assert_eq!(get_view(index), Some(view));
        writeln!(
            out,
            "view {} {} type={} id={} flags={} private={} read={} done={} gcd={} bits={}",
            index,
            view.name,
            ops.type_,
            id,
            ops.flags.bits(),
            ops.private_new.is_some() as i32,
            ops.read.is_some() as i32,
            ops.done.is_some() as i32,
            ops.get_column_data.is_some() as i32,
            ops.column_bits
        )
        .unwrap();
    }
    assert!(get_view(VIEW_COUNT).is_none());

    writeln!(
        out,
        "flags {} {} {} {} {} {}",
        VIEW_TREE_LIKE.bits(),
        VIEW_RESET_DISPLAY.bits(),
        OPEN_ALWAYS_LOAD.bits(),
        OPEN_PAGER_MODE.bits(),
        WATCH_INDEX.bits(),
        WATCH_REFS.bits()
    )
    .unwrap();
    let env = argv_env();
    writeln!(out, "argv_env commit={} head={}", std::str::from_utf8(&env.commit).unwrap(), std::str::from_utf8(&env.head).unwrap()).unwrap();
    writeln!(out, "sizes {} {} {} {}", tig::tig::SIZEOF_STR, tig::tig::SIZEOF_REF, tig::tig::SIZEOF_REV, tig::argv::SIZEOF_ARG).unwrap();
    for item in tig::tig::TOGGLE_MENU_ITEMS.iter() {
        writeln!(out, "toggle {}|{}|{}", item.hotkey as u8 as char, item.text, item.data).unwrap();
    }

    dump_argv(&mut out, "DIFF_INITIAL", &tig::GIT_DIFF_INITIAL!("E", "C", "X", "S", "old", "new"));
    dump_argv(&mut out, "DIFF_STAGED_INITIAL", &tig::GIT_DIFF_STAGED_INITIAL!("E", "X", "S", "new"));
    dump_argv(&mut out, "DIFF_STAGED", &tig::GIT_DIFF_STAGED!("E", "X", "P", "S", "W", "old", "new"));
    dump_argv(&mut out, "DIFF_UNSTAGED", &tig::GIT_DIFF_UNSTAGED!("E", "X", "P", "S", "W", "old", "new"));
    dump_argv(&mut out, "DIFF_STAGED_FILES", &tig::GIT_DIFF_STAGED_FILES!("O"));
    dump_argv(&mut out, "DIFF_UNSTAGED_FILES", &tig::GIT_DIFF_UNSTAGED_FILES!("O"));
    dump_argv(&mut out, "DIFF_BLAME", &tig::GIT_DIFF_BLAME!("E", "X", "P", "S", "W", "new"));
    dump_argv(&mut out, "DIFF_BLAME_NO_PARENT", &tig::GIT_DIFF_BLAME_NO_PARENT!("E", "X", "S", "new"));
    dump_argv(&mut out, "MAIN_LOG", &tig::GIT_MAIN_LOG!("E", "O", "M", "D", "R", "F", "N", "P"));
    dump_argv(&mut out, "MAIN_LOG_RAW", &tig::GIT_MAIN_LOG_RAW!("E", "O", "M", "D", "R", "F", "N"));
    writeln!(out, "encoding_arg {}", tig::io::encoding_arg()).unwrap();

    let expected = include_str!("c_tables.txt");
    for (line, (ours, theirs)) in out.lines().zip(expected.lines()).enumerate() {
        assert_eq!(ours, theirs, "line {} differs", line + 1);
    }
    assert_eq!(out.lines().count(), expected.lines().count());
}

#[test]
fn builtin_config_matches_c() {
    let expected: &[u8] = include_bytes!("c_builtin_config.txt");
    assert!(BUILTIN_CONFIG == expected, "BUILTIN_CONFIG differs from upstream src/builtin-config.c");
}
