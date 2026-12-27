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

//! tig — text-mode interface for git, Rust port.
//!
//! Function-by-function port of upstream tig (C); see `PORTING.md` for the conventions and
//! its "API notes" section for the cross-module API cheat sheet.  One module per C
//! source file.

#![allow(
    dead_code,
    unused_variables,
    unused_imports,
    unused_mut,
    unused_macros,
    non_upper_case_globals,
    non_snake_case,
    clippy::too_many_arguments,
    clippy::missing_safety_doc,
    clippy::new_without_default,
    clippy::len_without_is_empty,
    clippy::needless_range_loop,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::mut_from_ref,
    clippy::not_unsafe_ptr_arg_deref,
    clippy::type_complexity
)]
/* The libc crate announces with it that `time_t` of musl and `iconv()` of macOS will change in 1.0. */
#![cfg_attr(not(target_env = "gnu"), allow(deprecated))]
/* Rewriting these would move the control flow away from the C code it is compared with. */
#![allow(
    clippy::implicit_saturating_sub,
    clippy::manual_range_contains,
    clippy::needless_late_init,
    clippy::nonminimal_bool,
    clippy::while_immutable_condition,
    clippy::while_let_loop
)]

/* printf-like macros, `argv!`, `c_flags!`.  Must come first. */
#[macro_use]
mod macros;
/* The git command templates (`GIT_MAIN_LOG!` ...). */
#[macro_use]
pub mod git;

/* base */
pub mod platform;
#[macro_use]
pub mod string;
pub mod map;
pub mod parse;
pub mod request;
pub mod types;
pub mod utf8data;
pub mod util;

/* io */
pub mod apps;
pub mod argv;
pub mod io;
pub mod repo;
pub mod watch;

/* config */
pub mod keys;
pub mod line;
pub mod options;

/* ui */
pub mod curses;
pub mod display;
pub mod prompt;
pub mod line_editor;
pub mod prompt_history;
pub mod search;
pub mod ui;

/* viewcore */
pub mod draw;
pub mod view;
pub mod wrap;

/* app */
pub mod blob;
pub mod help;
pub mod log;
pub mod pager;
pub mod refdb;
pub mod reflog;
pub mod refs;
pub mod stash;
pub mod tig;

/* maingraph */
pub mod graph;
pub mod graph_v1;
pub mod graph_v2;
pub mod commit_graph_cache;
pub mod history_reader;
pub mod main_view;

/* difflike */
pub mod diff;
pub mod highlight;
pub mod side_by_side;
pub mod syntax;
pub mod stage;
pub mod status;

/* misc */
pub mod blame;
pub mod grep;
pub mod tree;
