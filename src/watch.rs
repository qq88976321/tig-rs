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

//! watch.c / watch.h — tracking of repository changes that require view refreshes.

use crate::options::opt;
use crate::refdb::get_ref_head;
use crate::repo::{index_diff, repo, IndexDiff};
use crate::string::{to_cstring, BString};
use crate::tig::SIZEOF_STR;
use crate::types::{REFRESH_MODE_AFTER_COMMAND, REFRESH_MODE_MANUAL};
use crate::util::Global;

/// `enum watch_event`.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WatchEvent {
    WATCH_EVENT_SWITCH_VIEW,
    WATCH_EVENT_AFTER_COMMAND,
    WATCH_EVENT_LOAD,
    WATCH_EVENT_PERIODIC,
}
pub use WatchEvent::*;

c_flags! {
    /// `enum watch_trigger`.
    pub struct WatchTrigger(u32) {
        NONE, WATCH_NONE = 0;
        INDEX_STAGED_YES, WATCH_INDEX_STAGED_YES = 1 << 0;
        INDEX_STAGED_NO, WATCH_INDEX_STAGED_NO = 1 << 1;
        INDEX_UNSTAGED_YES, WATCH_INDEX_UNSTAGED_YES = 1 << 2;
        INDEX_UNSTAGED_NO, WATCH_INDEX_UNSTAGED_NO = 1 << 3;
        INDEX_UNTRACKED_YES, WATCH_INDEX_UNTRACKED_YES = 1 << 4;
        INDEX_UNTRACKED_NO, WATCH_INDEX_UNTRACKED_NO = 1 << 5;
        HEAD, WATCH_HEAD = 1 << 6;
        STASH, WATCH_STASH = 1 << 7;
        REFS, WATCH_REFS = 1 << 8;
        INDEX_STAGED, WATCH_INDEX_STAGED = (1 << 0) | (1 << 1);
        INDEX_UNSTAGED, WATCH_INDEX_UNSTAGED = (1 << 2) | (1 << 3);
        INDEX_UNTRACKED, WATCH_INDEX_UNTRACKED = (1 << 4) | (1 << 5);
        INDEX, WATCH_INDEX = 0x3f;
    }
}

/// `struct watch`: node of the intrusive list of registered watches.
///
/// The watch functions take `*mut Watch` like C (`&mut view.watch` coerces; C `NULL` is
/// `std::ptr::null_mut()`).  A registered watch must stay at a fixed address: watches are
/// only ever embedded in the static views.
#[derive(Debug)]
pub struct Watch {
    pub next: *mut Watch,
    pub triggers: WatchTrigger,
    pub changed: WatchTrigger,
    pub state: WatchTrigger,
}

impl Watch {
    pub const fn new() -> Watch {
        Watch { next: std::ptr::null_mut(), triggers: WATCH_NONE, changed: WATCH_NONE, state: WATCH_NONE }
    }
}

impl Default for Watch {
    fn default() -> Watch {
        Watch::new()
    }
}

/// `static struct watch *watches`: head of the list of registered watches.
static WATCHES: Global<*mut Watch> = Global::new(std::ptr::null_mut());

pub fn watch_register(watch: *mut Watch, triggers: WatchTrigger) {
    watch_unregister(watch);

    unsafe {
        (*watch).next = *WATCHES.get();
        *WATCHES.get() = watch;

        (*watch).triggers = triggers;
        (*watch).changed = WATCH_NONE;
        (*watch).state = WATCH_NONE;
    }
}

pub fn watch_unregister(watch: *mut Watch) {
    unsafe {
        let mut pos = *WATCHES.get();
        let mut prev: *mut Watch = std::ptr::null_mut();

        while !pos.is_null() {
            if watch == pos {
                if prev.is_null() {
                    *WATCHES.get() = (*watch).next;
                } else {
                    (*prev).next = (*watch).next;
                }
                break;
            }
            prev = pos;
            pos = (*pos).next;
        }

        *watch = Watch::new();
    }
}

/// `struct watch_handler`.
struct WatchHandler {
    check: fn(handler: &mut WatchHandler, event: WatchEvent, check: WatchTrigger) -> WatchTrigger,
    triggers: WatchTrigger,
    last_modified: libc::time_t,
    diff: IndexDiff,
}

impl WatchHandler {
    const fn new(check: fn(&mut WatchHandler, WatchEvent, WatchTrigger) -> WatchTrigger, triggers: WatchTrigger) -> WatchHandler {
        WatchHandler { check, triggers, last_modified: 0, diff: IndexDiff { staged: 0, unstaged: 0, untracked: 0 } }
    }
}

/// C `check_file_mtime(&last_modified, path_fmt, ...)` with the path already formatted.
fn check_file_mtime(last_modified: &mut libc::time_t, path: &[u8]) -> bool {
    let has_changed = *last_modified != 0;

    /* FORMAT_BUFFER(path, sizeof(path), ...) */
    if path.len() >= SIZEOF_STR {
        return false;
    }

    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::lstat(to_cstring(path).as_ptr(), &mut stat) } < 0 || stat.st_mtime <= *last_modified {
        return false;
    }

    *last_modified = stat.st_mtime;
    has_changed
}

/// `check_file_mtime(&last_modified, "%s/<file>", repo.git_dir)`.
fn check_git_file_mtime(last_modified: &mut libc::time_t, file: &[u8]) -> bool {
    let git_dir = &repo().git_dir;
    let mut path = BString::with_capacity(git_dir.len() + 1 + file.len());

    path.extend_from_slice(git_dir);
    path.push(b'/');
    path.extend_from_slice(file);
    check_file_mtime(last_modified, &path)
}

fn watch_head_handler(handler: &mut WatchHandler, event: WatchEvent, check: WatchTrigger) -> WatchTrigger {
    if check_git_file_mtime(&mut handler.last_modified, b"HEAD") {
        return WATCH_HEAD;
    }

    // FIXME: check branch
    if let Some(head) = get_ref_head() {
        if check_file_mtime(&mut handler.last_modified, &bformat!("%s/refs/heads/%s", repo().git_dir, head.name())) {
            return WATCH_HEAD;
        }
    }

    WATCH_NONE
}

fn watch_stash_handler(handler: &mut WatchHandler, event: WatchEvent, check: WatchTrigger) -> WatchTrigger {
    if check_git_file_mtime(&mut handler.last_modified, b"refs/stash") {
        return WATCH_STASH;
    }

    WATCH_NONE
}

fn watch_index_handler(handler: &mut WatchHandler, event: WatchEvent, check: WatchTrigger) -> WatchTrigger {
    let mut changed = WATCH_NONE;
    let mut diff = IndexDiff::default();

    if event == WATCH_EVENT_AFTER_COMMAND {
        return if check_git_file_mtime(&mut handler.last_modified, b"index") { check } else { WATCH_NONE };
    }

    if event == WATCH_EVENT_SWITCH_VIEW {
        return WATCH_NONE;
    }

    if !index_diff(&mut diff, opt().show_untracked, opt().status_show_untracked_files, None) {
        return if check_git_file_mtime(&mut handler.last_modified, b"index") { check } else { WATCH_NONE };
    }

    if check.has(WATCH_INDEX_STAGED) && diff.staged != handler.diff.staged {
        if handler.last_modified != 0 {
            changed |= WATCH_INDEX_STAGED;
        }
        handler.diff.staged = diff.staged;
    }

    if check.has(WATCH_INDEX_UNSTAGED) && diff.unstaged != handler.diff.unstaged {
        if handler.last_modified != 0 {
            changed |= WATCH_INDEX_UNSTAGED;
        }
        handler.diff.unstaged = diff.unstaged;
    }

    if check.has(WATCH_INDEX_UNTRACKED) && diff.untracked != handler.diff.untracked {
        if handler.last_modified != 0 {
            changed |= WATCH_INDEX_UNTRACKED;
        }
        handler.diff.untracked = diff.untracked;
    }

    handler.last_modified = unsafe { libc::time(std::ptr::null_mut()) };

    changed
}

fn watch_refs_handler(handler: &mut WatchHandler, event: WatchEvent, check: WatchTrigger) -> WatchTrigger {
    if event == WATCH_EVENT_AFTER_COMMAND
        || check_git_file_mtime(&mut handler.last_modified, b"refs/heads")
        || check_git_file_mtime(&mut handler.last_modified, b"refs/tags")
        || check_git_file_mtime(&mut handler.last_modified, b"refs/notes")
        || check_git_file_mtime(&mut handler.last_modified, b"packed-refs")
    {
        handler.last_modified = unsafe { libc::time(std::ptr::null_mut()) };
        return WATCH_REFS;
    }

    WATCH_NONE
}

static WATCH_HANDLERS: Global<[WatchHandler; 4]> = Global::new([
    WatchHandler::new(watch_index_handler, WATCH_INDEX),
    WatchHandler::new(watch_head_handler, WATCH_HEAD),
    WatchHandler::new(watch_stash_handler, WATCH_STASH),
    WatchHandler::new(watch_refs_handler, WATCH_HEAD.union(WATCH_REFS)),
]);

fn watch_no_refresh(event: WatchEvent) -> bool {
    opt().refresh_mode == REFRESH_MODE_MANUAL || (opt().refresh_mode == REFRESH_MODE_AFTER_COMMAND && event != WATCH_EVENT_AFTER_COMMAND)
}

fn watch_apply_changes(source: *mut Watch, event: WatchEvent, changed: WatchTrigger) {
    if watch_no_refresh(event) {
        return;
    }

    unsafe {
        let mut watch = *WATCHES.get();

        while !watch.is_null() {
            let mut triggers = changed & (*watch).triggers;

            if source == watch {
                (*source).state |= triggers;
                watch = (*watch).next;
                continue;
            }

            if event == WATCH_EVENT_AFTER_COMMAND {
                (*watch).state = WATCH_NONE;
                triggers = (*watch).triggers;
            }

            (*watch).changed |= triggers;
            watch = (*watch).next;
        }
    }
}

/// C `watch_apply(source, changed)`; `source` may be null.
pub fn watch_apply(source: *mut Watch, changed: WatchTrigger) {
    watch_apply_changes(source, WATCH_EVENT_LOAD, changed);
}

fn watch_update_event(event: WatchEvent, trigger: WatchTrigger, mut changed: WatchTrigger) -> WatchTrigger {
    let mut timestamp: libc::time_t = 0;

    if watch_no_refresh(event) {
        return WATCH_NONE;
    }

    if event == WATCH_EVENT_AFTER_COMMAND {
        timestamp = unsafe { libc::time(std::ptr::null_mut()) };
    }

    for i in 0..WATCH_HANDLERS.get().len() {
        let handler = &mut WATCH_HANDLERS.get()[i];

        if event == WATCH_EVENT_AFTER_COMMAND {
            changed = handler.triggers;
            handler.last_modified = timestamp;
            continue;
        }

        if !repo().git_dir.is_empty() && trigger.has(handler.triggers) && (changed | handler.triggers) != changed {
            changed |= (handler.check)(handler, event, trigger);
        }
    }

    if !changed.is_empty() {
        watch_apply_changes(std::ptr::null_mut(), event, changed);
    }

    changed
}

/// `watch_trigger_unmask(triggers, set)`.
#[inline]
fn watch_trigger_unmask(triggers: WatchTrigger, set: WatchTrigger) -> WatchTrigger {
    triggers & !set
}

#[inline]
fn watch_unchanged_triggers(watch: *mut Watch) -> WatchTrigger {
    unsafe { watch_trigger_unmask((*watch).triggers, (*watch).changed) }
}

pub fn watch_update_single(watch: *mut Watch, event: WatchEvent) -> WatchTrigger {
    let trigger = watch_unchanged_triggers(watch);

    watch_update_event(event, trigger, unsafe { (*watch).changed })
}

pub fn watch_update(event: WatchEvent) -> WatchTrigger {
    let mut trigger = WATCH_NONE;

    /* Collect triggers to check. Skkipping watches that are already
     * marked dirty to avoid unnecessary checks. */
    unsafe {
        let mut watch = *WATCHES.get();

        while !watch.is_null() {
            trigger |= watch_unchanged_triggers(watch);
            watch = (*watch).next;
        }
    }

    watch_update_event(event, trigger, WATCH_NONE)
}

pub fn watch_periodic(interval: i32) -> i32 {
    static LAST_UPDATE: Global<libc::time_t> = Global::new(0);
    let mut delay = -1;

    if !WATCHES.get().is_null() && interval > 0 {
        let now = unsafe { libc::time(std::ptr::null_mut()) };

        if *LAST_UPDATE.get() == 0 || *LAST_UPDATE.get() + interval as libc::time_t <= now {
            watch_update(WATCH_EVENT_PERIODIC);
            *LAST_UPDATE.get() = now;
        }

        delay = ((now - *LAST_UPDATE.get() + interval as libc::time_t) * 1000) as i32;
    }

    delay
}

pub fn watch_dirty(watch: *mut Watch) -> bool {
    unsafe {
        let old_index = (*watch).state & WATCH_INDEX;
        let new_index = (*watch).changed & WATCH_INDEX;
        let index = watch_trigger_unmask(new_index, old_index);
        let other = watch_trigger_unmask((*watch).changed, WATCH_INDEX);
        let dirty = !(index | other).is_empty();

        (*watch).changed = WATCH_NONE;
        dirty
    }
}
