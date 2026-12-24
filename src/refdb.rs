//! refdb.c / refdb.h — the reference (branch/tag/remote) database.

use crate::argv::ArgvEnv;
use crate::string::{strcmp, strncmp, BString, Rev};
use crate::tig::SIZEOF_REV;
use crate::types::ReferenceType;
use crate::util::StatusCode;

/// `struct ref`.  Refs are allocated once, never freed and never moved, so they are handed
/// out as `&'static Ref`; refs for the same commit id are chained through `next`.
#[derive(Debug)]
pub struct Ref {
    pub next: *mut Ref,
    pub type_: ReferenceType,
    /// Commit SHA1 ID
    pub id: Rev,
    /// Is the ref still valid?
    pub valid: bool,
    /// Ref name; tag or head names are shortened.
    pub name: BString,
}

impl Ref {
    /// `ref->next`.
    #[inline]
    pub fn next(&self) -> Option<&'static Ref> {
        unsafe { self.next.as_ref() }
    }
}

/// `is_initial_commit()`.
#[inline]
pub fn is_initial_commit() -> bool {
    get_ref_head().is_none()
}

/// `is_head_commit(rev)`.
pub fn is_head_commit(rev: &[u8]) -> bool {
    strcmp(rev, b"HEAD") == 0 || get_ref_head().is_some_and(|head| strncmp(rev, &head.id, SIZEOF_REV - 1) == 0)
}

/// `ref_is_tag(ref)`.
#[inline]
pub fn ref_is_tag(ref_: &Ref) -> bool {
    ref_.type_ == ReferenceType::TAG || ref_.type_ == ReferenceType::LOCAL_TAG
}

/// `ref_is_remote(ref)`.
#[inline]
pub fn ref_is_remote(ref_: &Ref) -> bool {
    ref_.type_ == ReferenceType::REMOTE || ref_.type_ == ReferenceType::TRACKED_REMOTE
}

/// `foreach_ref_list(ref, id)`: `for ref_ in foreach_ref_list(id) { ... }`.
pub fn foreach_ref_list(id: &[u8]) -> impl Iterator<Item = &'static Ref> {
    ref_list_iter(get_ref_list(id))
}

/// Iterate a ref chain starting at `first` (`for (; ref; ref = ref->next)`).
pub fn ref_list_iter(first: Option<&'static Ref>) -> impl Iterator<Item = &'static Ref> {
    let mut current = first;
    std::iter::from_fn(move || {
        let ref_ = current?;
        current = ref_.next();
        Some(ref_)
    })
}

pub fn get_ref_head() -> Option<&'static Ref> {
    todo!("get_ref_head")
}

pub fn get_ref_list(id: &[u8]) -> Option<&'static Ref> {
    todo!("get_ref_list")
}

pub fn get_canonical_ref(id: &[u8]) -> Option<&'static Ref> {
    todo!("get_canonical_ref")
}

pub fn ref_list_contains_tag(id: &[u8]) -> bool {
    todo!("ref_list_contains_tag")
}

pub fn load_refs(force: bool) -> StatusCode {
    todo!("load_refs")
}

/// C `add_ref(id, name, remote_name, head)` (C edits `name` in place; here it is read only).
pub fn add_ref(id: &[u8], name: &[u8], remote_name: &[u8], head: &[u8]) -> StatusCode {
    todo!("add_ref")
}

pub fn ref_compare(ref1: &Ref, ref2: &Ref) -> i32 {
    todo!("ref_compare")
}

pub fn ref_update_env(env: &mut ArgvEnv, ref_: &Ref, recurse: bool) {
    todo!("ref_update_env")
}

pub fn refs_contain_tag() -> bool {
    todo!("refs_contain_tag")
}

/// `ref_visitor_fn` minus the `void *data` (capture it); return false to stop.
pub type RefVisitorFn<'a> = &'a mut dyn FnMut(&'static Ref) -> bool;

/// C `foreach_ref(visitor, data)`.  NB: C visits in the iteration order of the name hash
/// table (libiberty hashtab with `htab_hash_string`); that order is observable (refs view
/// before sorting), so the port must reproduce it.
pub fn foreach_ref(visitor: RefVisitorFn<'_>) {
    todo!("foreach_ref")
}

/// `struct ref_format`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefFormat {
    pub start: BString,
    pub end: BString,
}

/// `struct ref_format **`: `None` (C `NULL`) or one optional format per reference type,
/// indexed by `ReferenceType as usize`.
pub type RefFormats = Option<Box<[Option<RefFormat>; ReferenceType::COUNT]>>;

/// C `get_ref_format(formats, ref)`: the format for the ref's type (with the C fallbacks),
/// or the empty default format.
pub fn get_ref_format<'a>(formats: &'a RefFormats, ref_: &Ref) -> &'a RefFormat {
    todo!("get_ref_format")
}

pub fn parse_ref_formats<S: AsRef<[u8]>>(formats: &mut RefFormats, argv: &[S]) -> StatusCode {
    todo!("parse_ref_formats")
}

/// C `format_ref_formats(formats, buf, bufsize)`.
pub fn format_ref_formats(formats: &RefFormats, buf: &mut BString, bufsize: usize) -> StatusCode {
    todo!("format_ref_formats")
}
