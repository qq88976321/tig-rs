//! watch.c / watch.h — tracking of repository changes that require view refreshes.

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

pub fn watch_register(watch: *mut Watch, triggers: WatchTrigger) {
    todo!("watch_register")
}

pub fn watch_unregister(watch: *mut Watch) {
    todo!("watch_unregister")
}

pub fn watch_dirty(watch: *mut Watch) -> bool {
    todo!("watch_dirty")
}

pub fn watch_update(event: WatchEvent) -> WatchTrigger {
    todo!("watch_update")
}

pub fn watch_update_single(watch: *mut Watch, event: WatchEvent) -> WatchTrigger {
    todo!("watch_update_single")
}

/// C `watch_apply(source, changed)`; `source` may be null.
pub fn watch_apply(source: *mut Watch, changed: WatchTrigger) {
    todo!("watch_apply")
}

pub fn watch_periodic(interval: i32) -> i32 {
    todo!("watch_periodic")
}
