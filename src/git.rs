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

//! git.h — argv-style git command templates.
//!
//! Every C macro `GIT_X(args...)` (used as `const char *argv[] = { GIT_X(...) };`) is a
//! Rust macro `GIT_X!(args...)` that expands to an [`argv!`] array (`[&[u8]; N]`, no NULL
//! terminator).  Arguments are [`crate::argv::IntoArg`] values (`&str`, `&[u8]`,
//! `&BString`, ...).  Generated from `include/tig/git.h`.
//!
//! ```ignore
//! let argv = GIT_MAIN_LOG_RAW!(encoding_arg(), commit_order_arg(), "%(mainargs)", "%(diffargs)",
//!                              "%(revargs)", "%(fileargs)", show_notes_arg());
//! begin_update(view, None, Some(&argv), flags)
//! ```

/// `GIT_DIFF_INITIAL(encoding_arg, cached_arg, context_arg, space_arg, old_name, new_name)`
#[macro_export]
macro_rules! GIT_DIFF_INITIAL {
    ($encoding_arg:expr, $cached_arg:expr, $context_arg:expr, $space_arg:expr, $old_name:expr, $new_name:expr) => {
        $crate::argv!["git", "diff", $encoding_arg, "--no-color", "--patch-with-stat", $cached_arg, $context_arg, $space_arg, "--", $old_name, $new_name]
    };
}

/// `GIT_DIFF_STAGED_INITIAL(encoding_arg, context_arg, space_arg, new_name)`
#[macro_export]
macro_rules! GIT_DIFF_STAGED_INITIAL {
    ($encoding_arg:expr, $context_arg:expr, $space_arg:expr, $new_name:expr) => {
        $crate::GIT_DIFF_INITIAL!($encoding_arg, "--cached", $context_arg, $space_arg, "", $new_name)
    };
}

/// `GIT_DIFF_STAGED(encoding_arg, order_arg, context_arg, prefix_arg, space_arg, word_diff_arg, old_name, new_name)`
///
/// Not in C: `order_arg` (also in `GIT_DIFF_UNSTAGED`) is `-O<file>` for `diff.orderFile`,
/// which the plumbing commands do not read themselves; `--ita-invisible-in-index` (also in `GIT_DIFF_STAGED_FILES`) keeps paths added
/// with `git add --intent-to-add` out of the staged changes; they are unstaged additions.
#[macro_export]
macro_rules! GIT_DIFF_STAGED {
    ($encoding_arg:expr, $order_arg:expr, $context_arg:expr, $prefix_arg:expr, $space_arg:expr, $word_diff_arg:expr, $old_name:expr, $new_name:expr) => {
        $crate::argv!["git", "diff-index", $encoding_arg, "--textconv", "--patch-with-stat", "-C", "--cached", "--ita-invisible-in-index", "--diff-filter=ACDMRTXB", $order_arg, $crate::argv::DIFF_ARGS, "%(cmdlineargs)", $context_arg, $prefix_arg, $space_arg, $word_diff_arg, "HEAD", "--", $old_name, $new_name]
    };
}

/// `GIT_DIFF_UNSTAGED(encoding_arg, order_arg, context_arg, prefix_arg, space_arg, word_diff_arg, old_name, new_name)`
#[macro_export]
macro_rules! GIT_DIFF_UNSTAGED {
    ($encoding_arg:expr, $order_arg:expr, $context_arg:expr, $prefix_arg:expr, $space_arg:expr, $word_diff_arg:expr, $old_name:expr, $new_name:expr) => {
        $crate::argv!["git", "diff-files", $encoding_arg, "--textconv", "--patch-with-stat", "-C", $order_arg, $crate::argv::DIFF_ARGS, "%(cmdlineargs)", $context_arg, $prefix_arg, $space_arg, $word_diff_arg, "--", $old_name, $new_name]
    };
}

/// `GIT_DIFF_STAGED_FILES(output_arg)`
#[macro_export]
macro_rules! GIT_DIFF_STAGED_FILES {
    ($output_arg:expr) => {
        $crate::argv!["git", "diff-index", $output_arg, "%(cmdlineargs)", "--diff-filter=ACDMRTXB", "-C", "--cached", "--ita-invisible-in-index", "HEAD", "--", "%(fileargs)"]
    };
}

/// `GIT_DIFF_UNSTAGED_FILES(output_arg)`
#[macro_export]
macro_rules! GIT_DIFF_UNSTAGED_FILES {
    ($output_arg:expr) => {
        $crate::argv!["git", "diff-files", $output_arg, "%(cmdlineargs)", "--", "%(fileargs)"]
    };
}

/// `GIT_DIFF_BLAME(encoding_arg, context_arg, prefix_arg, space_arg, word_diff_arg, new_name)`
#[macro_export]
macro_rules! GIT_DIFF_BLAME {
    ($encoding_arg:expr, $context_arg:expr, $prefix_arg:expr, $space_arg:expr, $word_diff_arg:expr, $new_name:expr) => {
        $crate::argv!["git", "diff-files", $encoding_arg, "--textconv", "--patch-with-stat", "-C", $context_arg, $prefix_arg, $space_arg, $word_diff_arg, "--", $new_name]
    };
}

/// `GIT_DIFF_BLAME_NO_PARENT(encoding_arg, context_arg, space_arg, new_name)`
#[macro_export]
macro_rules! GIT_DIFF_BLAME_NO_PARENT {
    ($encoding_arg:expr, $context_arg:expr, $space_arg:expr, $new_name:expr) => {
        $crate::GIT_DIFF_INITIAL!($encoding_arg, "", $context_arg, $space_arg, "/dev/null", $new_name)
    };
}

/// `GIT_MAIN_LOG(encoding_arg, commit_order_arg, mainargs, diffargs, revargs, fileargs, show_notes_arg, pretty_arg)`
#[macro_export]
macro_rules! GIT_MAIN_LOG {
    ($encoding_arg:expr, $commit_order_arg:expr, $mainargs:expr, $diffargs:expr, $revargs:expr, $fileargs:expr, $show_notes_arg:expr, $pretty_arg:expr) => {
        $crate::argv!["git", "log", $encoding_arg, $commit_order_arg, $mainargs, $diffargs, $revargs, "--date=raw", "--parents", "--no-color", $show_notes_arg, $pretty_arg, "--", $fileargs]
    };
}

/// `GIT_MAIN_LOG_RAW(encoding_arg, commit_order_arg, mainargs, diffargs, revargs, fileargs, show_notes_arg)`
#[macro_export]
macro_rules! GIT_MAIN_LOG_RAW {
    ($encoding_arg:expr, $commit_order_arg:expr, $mainargs:expr, $diffargs:expr, $revargs:expr, $fileargs:expr, $show_notes_arg:expr) => {
        $crate::GIT_MAIN_LOG!($encoding_arg, $commit_order_arg, $mainargs, $diffargs, $revargs, $fileargs, $show_notes_arg, "--pretty=raw")
    };
}
