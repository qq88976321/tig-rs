//! refdb.c / refdb.h — the reference (branch/tag/remote) database.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use crate::argv::{argv_from_string_no_quotes, Argv, ArgvEnv};
use crate::io::{io_run_load, Io};
use crate::map::{string_map_foreach, string_map_get, string_map_put_to, StringMap};
use crate::repo::{load_repo_head, repo};
use crate::string::{
    cstr, getenv, prefixcmp, strchr, strcmp, strcmp_numeric, string_copy_rev, string_ncopy, string_ncopy_do, strncmp, BString, Rev,
};
use crate::tig::{SIZEOF_REV, SIZEOF_STR};
use crate::types::{enum_name_copy, string_enum_compare, ReferenceType, REFERENCE_TYPE_MAP};
use crate::util::{Global, StatusCode, ERROR_OUT_OF_MEMORY, SUCCESS};
use crate::watch::{watch_apply, WatchTrigger, WATCH_HEAD, WATCH_NONE, WATCH_REFS};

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

/*
 * The database.
 */

/// `struct ref *` as stored in the name map (`Default` = C `NULL`, an empty slot value).
#[derive(Clone, Copy, PartialEq, Eq)]
struct RefPtr(*mut Ref);

impl Default for RefPtr {
    fn default() -> RefPtr {
        RefPtr(std::ptr::null_mut())
    }
}

/// Hasher for commit ids (hex strings): a multiply-rotate over 8 byte words.
#[derive(Default)]
pub struct IdHasher(u64);

const ID_HASH_SEED: u64 = 0x517c_c1b7_2722_0a95;

impl Hasher for IdHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut hash = self.0;
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let word = u64::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7]]);
            hash = (hash.rotate_left(5) ^ word).wrapping_mul(ID_HASH_SEED);
        }
        for &byte in chunks.remainder() {
            hash = (hash.rotate_left(5) ^ byte as u64).wrapping_mul(ID_HASH_SEED);
        }
        self.0 = hash;
    }

    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.0 = (self.0.rotate_left(5) ^ n as u64).wrapping_mul(ID_HASH_SEED);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }
}

type IdMap = HashMap<Rev, *mut Ref, BuildHasherDefault<IdHasher>>;

/// `static struct ref *refs_head`
static REFS_HEAD: Global<*mut Ref> = Global::new(std::ptr::null_mut());
/// `static size_t refs_tags`
static REFS_TAGS: Global<usize> = Global::new(0);

/// `DEFINE_STRING_MAP(refs_by_name, struct ref *, name, 32)`.  The iteration order of this
/// map is what `foreach_ref()` exposes, so it has to be the C hash table (`map.rs`).
static REFS_BY_NAME: Global<StringMap<RefPtr>> = Global::new(StringMap::new(32));

/// `DEFINE_STRING_MAP(refs_by_id, struct ref *, id, 16)`.  Never iterated in C, only looked
/// up (once per commit while loading and drawing), so this is a plain hash map keyed by the
/// inline id; the value is the head of the ref list for that id.
static REFS_BY_ID: Global<IdMap> = Global::new(HashMap::with_hasher(BuildHasherDefault::new()));

/// The map key of a C string id; `None` when no ref can have that id (ids are stored in
/// `char id[SIZEOF_REV]`, i.e. at most 40 bytes).
#[inline]
fn id_key(id: &[u8]) -> Option<Rev> {
    let id = cstr(id);
    if id.len() > SIZEOF_REV - 1 {
        None
    } else {
        Some(Rev::from_bytes(id))
    }
}

pub fn ref_compare(ref1: &Ref, ref2: &Ref) -> i32 {
    if ref1.type_ != ref2.type_ {
        return ref1.type_ as i32 - ref2.type_ as i32;
    }
    strcmp_numeric(&ref1.name, &ref2.name)
}

fn ref_canonical_compare(ref1: &Ref, ref2: &Ref) -> i32 {
    let tag_diff = ref_is_tag(ref2) as i32 - ref_is_tag(ref1) as i32;

    if tag_diff != 0 {
        return tag_diff;
    }
    if ref1.type_ != ref2.type_ {
        return ref1.type_ as i32 - ref2.type_ as i32;
    }
    strcmp_numeric(&ref1.name, &ref2.name)
}

/// `ref_visitor_fn` minus the `void *data` (capture it); return false to stop.
pub type RefVisitorFn<'a> = &'a mut dyn FnMut(&'static Ref) -> bool;

/// C `foreach_ref_visitor(data, value)`.
#[inline]
fn foreach_ref_visitor(visitor: &mut dyn FnMut(&'static Ref) -> bool, value: RefPtr) -> bool {
    let ref_: &'static Ref = unsafe { &*value.0 };

    if !ref_.valid {
        return true;
    }
    visitor(ref_)
}

/// C `foreach_ref(visitor, data)`.  NB: C visits in the iteration order of the name hash
/// table (libiberty hashtab with `htab_hash_string`); that order is observable (refs view
/// before sorting), so the port must reproduce it.
pub fn foreach_ref(visitor: RefVisitorFn<'_>) {
    string_map_foreach(REFS_BY_NAME.get(), &mut |value: &mut RefPtr| foreach_ref_visitor(visitor, *value));
}

pub fn get_ref_head() -> Option<&'static Ref> {
    unsafe { (*REFS_HEAD.get()).as_ref() }
}

pub fn get_ref_list(id: &[u8]) -> Option<&'static Ref> {
    let map = REFS_BY_ID.get();

    if map.is_empty() {
        return None;
    }
    let key = id_key(id)?;
    match map.get(&key) {
        Some(&list) => unsafe { list.as_ref() },
        None => None,
    }
}

pub fn get_canonical_ref(id: &[u8]) -> Option<&'static Ref> {
    let mut ref_: Option<&'static Ref> = None;

    for pos in foreach_ref_list(id) {
        if ref_.is_none_or(|ref_| ref_canonical_compare(pos, ref_) < 0) {
            ref_ = Some(pos);
        }
    }

    ref_
}

pub fn ref_list_contains_tag(id: &[u8]) -> bool {
    foreach_ref_list(id).any(ref_is_tag)
}

/// `struct ref_opt`.  (C keeps pointers to `repo.upstream`/`repo.head`; the values cannot
/// change while refs are being added.)
struct RefOpt<'a> {
    remote: &'a [u8],
    head: &'a [u8],
    changed: WatchTrigger,
}

fn add_ref_to_id_map(ref_: *mut Ref) -> StatusCode {
    unsafe {
        let ref_lists_slot: &mut *mut Ref = REFS_BY_ID.get().entry((*ref_).id).or_insert(std::ptr::null_mut());

        /* First remove the ref from the ID list, to ensure that it is
         * reinserted at the right position if the type changes. */
        {
            let mut list = *ref_lists_slot;
            let mut prev: *mut Ref = std::ptr::null_mut();

            while !list.is_null() {
                if list == ref_ {
                    if prev.is_null() {
                        *ref_lists_slot = (*ref_).next;
                    } else {
                        (*prev).next = (*ref_).next;
                    }
                }
                prev = list;
                list = (*list).next;
            }

            (*ref_).next = std::ptr::null_mut();
        }

        if ref_lists_slot.is_null() || ref_compare(&*ref_, &**ref_lists_slot) <= 0 {
            (*ref_).next = *ref_lists_slot;
            *ref_lists_slot = ref_;
        } else {
            let mut list = *ref_lists_slot;

            while !(*list).next.is_null() {
                if ref_compare(&*ref_, &*(*list).next) <= 0 {
                    break;
                }
                list = (*list).next;
            }

            (*ref_).next = (*list).next;
            (*list).next = ref_;
        }
    }

    SUCCESS
}

fn remove_ref_from_id_map(ref_: *mut Ref) {
    unsafe {
        let map = REFS_BY_ID.get();
        let key = (*ref_).id;
        let Some(ref_slot) = map.get_mut(&key) else {
            return;
        };
        let mut list = *ref_slot;
        let mut prev: *mut Ref = std::ptr::null_mut();

        while !list.is_null() {
            if list != ref_ {
                prev = list;
                list = (*list).next;
                continue;
            }

            if prev.is_null() {
                *ref_slot = (*ref_).next;
            } else {
                (*prev).next = (*ref_).next;
            }
            (*ref_).next = std::ptr::null_mut();
            break;
        }

        if ref_slot.is_null() {
            map.remove(&key);
        }
    }
}

/// C `memcmp(ref1, ref2, sizeof(*ref))`: the fixed part of `struct ref`, which ends with the
/// first byte of the name.
fn ref_memcmp(ref1: &Ref, ref2: &Ref) -> bool {
    ref1.next != ref2.next
        || ref1.type_ != ref2.type_
        || ref1.id != ref2.id
        || ref1.valid != ref2.valid
        || ref1.name.first().copied().unwrap_or(0) != ref2.name.first().copied().unwrap_or(0)
}

fn add_to_refs(id: &[u8], name: &[u8], opt: &mut RefOpt<'_>) -> StatusCode {
    let mut id = id;
    let mut name = name;
    let mut ref_: *mut Ref;
    let mut type_ = ReferenceType::OTHER;
    let mut ref_slot: Option<&'static mut RefPtr> = None;

    if prefixcmp(name, b"refs/tags/") == 0 {
        type_ = ReferenceType::TAG;
        if name.len() > 3 && name.ends_with(b"^{}") {
            name = &name[..name.len() - 3];
        } else {
            type_ = ReferenceType::LOCAL_TAG;
        }

        /* Don't remove the prefix if there is already a branch
         * with the same name. */
        let short = &name["refs/tags/".len()..];
        let existing = string_map_get(REFS_BY_NAME.get(), short).map_or(std::ptr::null_mut(), |value| value.0);
        if existing.is_null() || ref_is_tag(unsafe { &*existing }) {
            name = short;
        }
    } else if prefixcmp(name, b"refs/remotes/") == 0 {
        type_ = ReferenceType::REMOTE;
        name = &name["refs/remotes/".len()..];
        if strcmp(opt.remote, name) == 0 {
            type_ = ReferenceType::TRACKED_REMOTE;
        }
    } else if prefixcmp(name, b"refs/replace/") == 0 {
        type_ = ReferenceType::REPLACE;
        id = &name["refs/replace/".len()..];
        name = b"replaced";
    } else if prefixcmp(name, b"refs/heads/") == 0 {
        type_ = ReferenceType::BRANCH;
        name = &name["refs/heads/".len()..];
        if cstr(opt.head).len() == name.len() && strncmp(opt.head, name, name.len()) == 0 {
            type_ = ReferenceType::HEAD;
        }
    } else if strcmp(name, b"refs/stash") == 0 {
        type_ = ReferenceType::STASH;
        name = &name["refs/".len()..];
    } else if prefixcmp(name, b"refs/notes/") == 0 {
        type_ = ReferenceType::NOTE;
        name = &name["refs/".len()..];
    } else if prefixcmp(name, b"refs/prefetch/") == 0 {
        type_ = ReferenceType::PREFETCH;
        name = &name["refs/".len()..];
    } else if strcmp(name, b"HEAD") == 0 {
        /* Handle the case of HEAD not being a symbolic ref,
         * i.e. during a rebase. */
        if !cstr(opt.head).is_empty() {
            return SUCCESS;
        }
        type_ = ReferenceType::HEAD;
    }

    /* If we are reloading or it's an annotated tag, replace the
     * previous SHA1 with the resolved commit id; relies on the fact
     * git-ls-remote lists the commit id of an annotated tag right
     * before the commit id it points to. */
    if type_ == ReferenceType::REPLACE {
        ref_ = match id_key(id) {
            Some(key) => REFS_BY_ID.get().remove(&key).unwrap_or(std::ptr::null_mut()),
            None => std::ptr::null_mut(),
        };
    } else {
        /* The slot stays borrowed until it is filled in below: asking the map twice
         * would count the new element twice (C fills in the `void **` it got). */
        match string_map_put_to(REFS_BY_NAME.get(), name) {
            Some(slot) => {
                ref_ = slot.0;
                ref_slot = Some(slot);
            }
            None => return ERROR_OUT_OF_MEMORY,
        }
    }

    if ref_.is_null() {
        /* calloc(): type 0 (REFERENCE_HEAD), empty id, not valid. */
        ref_ = Box::into_raw(Box::new(Ref {
            next: std::ptr::null_mut(),
            type_: ReferenceType::HEAD,
            id: Rev::new(),
            valid: false,
            name: name.to_vec(),
        }));
        if let Some(slot) = ref_slot {
            slot.0 = ref_;
        }
    }

    unsafe {
        if strncmp(&(*ref_).id, id, id.len()) != 0 || (*ref_).type_ != type_ {
            opt.changed |= WATCH_REFS;
            if !(&(*ref_).id).is_empty() {
                remove_ref_from_id_map(ref_);
            }
        }

        (*ref_).valid = true;
        (*ref_).type_ = type_;
        string_ncopy_do(&mut (*ref_).id, SIZEOF_REV, id);

        if type_ == ReferenceType::HEAD {
            let refs_head = *REFS_HEAD.get();

            if refs_head.is_null() || (refs_head != ref_ && ref_memcmp(&*refs_head, &*ref_)) {
                opt.changed |= WATCH_HEAD;
            }
            *REFS_HEAD.get() = ref_;
        }
    }

    if type_ == ReferenceType::TAG {
        *REFS_TAGS.get() += 1;
    }

    add_ref_to_id_map(ref_)
}

fn read_ref(id: &[u8], name: &[u8], opt: &mut RefOpt<'_>) -> StatusCode {
    add_to_refs(cstr(id), cstr(name), opt)
}

fn invalidate_refs(ref_: *mut Ref) -> bool {
    unsafe {
        (*ref_).valid = false;
        (*ref_).next = std::ptr::null_mut();
    }
    true
}

fn cleanup_refs(opt: &mut RefOpt<'_>, ref_: *mut Ref) -> bool {
    unsafe {
        if !(*ref_).valid {
            (*ref_).id.clear();
            opt.changed |= WATCH_REFS;
        }
    }

    true
}

fn reload_refs(force: bool) -> StatusCode {
    let mut io = Io::new();
    let mut ls_remote_argv = Argv::from_slice(&["git", "show-ref", "--head", "--dereference"]);
    let old_repo_head: BString = repo().head.clone();
    let mut changed = WATCH_NONE;
    let env = getenv("TIG_LS_REMOTE");

    if let Some(env) = env {
        if !env.is_empty() {
            let mut ls_remote_cmd = BString::new();

            string_ncopy(&mut ls_remote_cmd, SIZEOF_STR, env);
            ls_remote_argv = Argv::new();
            if !argv_from_string_no_quotes(&mut ls_remote_argv, &ls_remote_cmd) {
                return error!("Failed to parse TIG_LS_REMOTE: %s", env);
            }
        }
    }

    if repo().git_dir.is_empty() {
        return SUCCESS;
    }

    if force || repo().head.is_empty() {
        load_repo_head();
    }

    if strcmp(&old_repo_head, &repo().head) != 0 {
        changed |= WATCH_HEAD;
    }

    *REFS_HEAD.get() = std::ptr::null_mut();
    *REFS_TAGS.get() = 0;
    REFS_BY_ID.get().clear();
    string_map_foreach(REFS_BY_NAME.get(), &mut |value: &mut RefPtr| invalidate_refs(value.0));

    /* C: `opt = { repo.upstream, repo.head, WATCH_NONE }` holds pointers into `repo`. */
    let remote: BString = repo().upstream.clone();
    let head: BString = repo().head.clone();
    let mut opt = RefOpt { remote: &remote, head: &head, changed };

    let code = io_run_load(&mut io, &ls_remote_argv, b" \t", &mut |id: &[u8], name: &[u8]| read_ref(id, name, &mut opt));
    if code != SUCCESS {
        return code;
    }

    string_map_foreach(REFS_BY_NAME.get(), &mut |value: &mut RefPtr| cleanup_refs(&mut opt, value.0));

    if !opt.changed.is_empty() {
        watch_apply(std::ptr::null_mut(), opt.changed);
    }

    SUCCESS
}

pub fn load_refs(force: bool) -> StatusCode {
    static LOADED: Global<bool> = Global::new(false);

    if !force && *LOADED.get() {
        return SUCCESS;
    }

    *LOADED.get() = true;
    reload_refs(force)
}

/// C `add_ref(id, name, remote_name, head)` (C edits `name` in place; here it is read only).
pub fn add_ref(id: &[u8], name: &[u8], remote_name: &[u8], head: &[u8]) -> StatusCode {
    let mut opt = RefOpt { remote: remote_name, head, changed: WATCH_NONE };

    add_to_refs(cstr(id), cstr(name), &mut opt)
}

pub fn ref_update_env(env: &mut ArgvEnv, ref_: &Ref, recurse: bool) {
    let clear = if recurse { ref_.next.is_null() } else { true };

    if recurse {
        if let Some(next) = ref_.next() {
            ref_update_env(env, next, true);
        }
    }

    if clear {
        env.tag.clear();
        env.remote.clear();
        env.branch.clear();
    }

    string_copy_rev(&mut env.commit, &ref_.id);
    string_ncopy(&mut env.refname, SIZEOF_STR, &ref_.name);

    if ref_is_tag(ref_) {
        string_ncopy(&mut env.tag, SIZEOF_STR, &ref_.name);
    } else if ref_is_remote(ref_) {
        let Some(sep) = strchr(&ref_.name, b'/') else {
            return;
        };

        string_ncopy(&mut env.remote, SIZEOF_STR, &ref_.name[..sep]);
        string_ncopy(&mut env.branch, SIZEOF_STR, &ref_.name[sep + 1..]);
    } else if ref_.type_ == ReferenceType::BRANCH || ref_.type_ == ReferenceType::HEAD {
        string_ncopy(&mut env.branch, SIZEOF_STR, &ref_.name);
    }
}

pub fn refs_contain_tag() -> bool {
    *REFS_TAGS.get() > 0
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
    static DEFAULT_FORMAT: RefFormat = RefFormat { start: Vec::new(), end: Vec::new() };

    if let Some(ref_formats) = formats {
        let mut format = ref_formats[ref_.type_ as usize].as_ref();

        if format.is_none() && ref_is_tag(ref_) {
            format = ref_formats[ReferenceType::TAG as usize].as_ref();
        }
        if format.is_none() && ref_is_remote(ref_) {
            format = ref_formats[ReferenceType::REMOTE as usize].as_ref();
        }
        if format.is_none() {
            format = ref_formats[ReferenceType::BRANCH as usize].as_ref();
        }
        if let Some(format) = format {
            return format;
        }
    }

    &DEFAULT_FORMAT
}

fn parse_ref_format_arg(ref_formats: &mut [Option<RefFormat>; ReferenceType::COUNT], arg: &[u8]) -> StatusCode {
    let map = &REFERENCE_TYPE_MAP;
    let arg = cstr(arg);
    let mut arglen = arg.len();
    let mut pos = 0;

    while pos < arg.len() && arglen > 0 {
        for type_ in 0..map.size() {
            let entry = &map.entries[type_];

            if arglen < entry.namelen || string_enum_compare(&arg[pos..], entry.name.as_bytes(), entry.namelen) != 0 {
                continue;
            }

            ref_formats[type_] = Some(RefFormat { start: arg[..pos].to_vec(), end: arg[pos + entry.namelen..].to_vec() });
            return SUCCESS;
        }
        pos += 1;
        arglen -= 1;
    }

    error!("Unknown ref format: %s", arg)
}

pub fn parse_ref_formats<S: AsRef<[u8]>>(formats: &mut RefFormats, argv: &[S]) -> StatusCode {
    let ref_formats = formats.get_or_insert_with(|| Box::new(std::array::from_fn(|_| None)));

    for arg in argv {
        let code = parse_ref_format_arg(ref_formats, arg.as_ref());
        if code != SUCCESS {
            return code;
        }
    }

    SUCCESS
}

/// C `format_ref_formats(formats, buf, bufsize)`.
pub fn format_ref_formats(formats: &RefFormats, buf: &mut BString, bufsize: usize) -> StatusCode {
    let map = &REFERENCE_TYPE_MAP;
    let mut name = BString::new();
    let mut bufpos = 0;
    let mut sep = "";

    let Some(formats) = formats else {
        return SUCCESS;
    };

    for type_ in 0..map.size() {
        let Some(format) = &formats[type_] else {
            continue;
        };

        if !enum_name_copy(&mut name, SIZEOF_STR, map.entries[type_].name.as_bytes())
            || !string_format_from!(*buf, bufsize, &mut bufpos, "%s%s%s%s", sep, format.start, name, format.end)
        {
            return error!("No space left in buffer");
        }

        sep = " ";
    }

    SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_ref(type_: ReferenceType, name: &[u8]) -> Ref {
        Ref { next: std::ptr::null_mut(), type_, id: Rev::new(), valid: true, name: name.to_vec() }
    }

    #[test]
    fn compare() {
        let head = new_ref(ReferenceType::HEAD, b"master");
        let branch = new_ref(ReferenceType::BRANCH, b"v10");
        let branch2 = new_ref(ReferenceType::BRANCH, b"v9");
        let tag = new_ref(ReferenceType::TAG, b"v1.0");
        let local_tag = new_ref(ReferenceType::LOCAL_TAG, b"v0.9");

        assert!(ref_compare(&head, &branch) < 0);
        /* strcmp_numeric() returns `num2 - num1`: the higher number sorts first. */
        assert!(ref_compare(&branch, &branch2) < 0, "numeric compare: v10 sorts before v9");
        assert_eq!(ref_compare(&tag, &tag), 0);
        assert!(ref_compare(&tag, &local_tag) < 0);
        /* Tags come first in the canonical order. */
        assert!(ref_canonical_compare(&tag, &head) < 0);
        assert!(ref_canonical_compare(&head, &local_tag) > 0);
        assert!(ref_canonical_compare(&head, &branch) < 0);
        assert!(ref_canonical_compare(&tag, &local_tag) < 0);
    }

    #[test]
    fn formats() {
        let mut formats: RefFormats = None;
        let mut buf = BString::new();

        assert_eq!(format_ref_formats(&formats, &mut buf, SIZEOF_STR), SUCCESS);
        assert!(buf.is_empty());

        assert_eq!(parse_ref_formats(&mut formats, &["[branch]", "<tag>", "{remote}", "hide:local-tag", "*HEAD"]), SUCCESS);
        assert_eq!(format_ref_formats(&formats, &mut buf, SIZEOF_STR), SUCCESS);
        assert_eq!(bstr::BStr::new(&buf), "*head [branch] {remote} <tag> hide:local-tag");

        let head = new_ref(ReferenceType::HEAD, b"master");
        let tracked = new_ref(ReferenceType::TRACKED_REMOTE, b"origin/master");
        let local_tag = new_ref(ReferenceType::LOCAL_TAG, b"v1");
        let stash = new_ref(ReferenceType::STASH, b"stash");
        assert_eq!(get_ref_format(&formats, &head).start, b"*");
        assert_eq!(get_ref_format(&formats, &tracked), &RefFormat { start: b"{".to_vec(), end: b"}".to_vec() });
        assert_eq!(get_ref_format(&formats, &local_tag), &RefFormat { start: b"hide:".to_vec(), end: b"".to_vec() });
        assert_eq!(get_ref_format(&formats, &stash).start, b"[");
        assert_eq!(get_ref_format(&None, &stash), &RefFormat::default());

        /* "tracked-remote" contains "remote" but matches the earlier map entry first. */
        assert_eq!(parse_ref_formats(&mut formats, &["(tracked-remote)"]), SUCCESS);
        assert_eq!(get_ref_format(&formats, &tracked).start, b"(");
        assert_eq!(get_ref_format(&formats, &tracked).end, b")");

        assert_ne!(parse_ref_formats(&mut formats, &["nothing"]), SUCCESS);
        assert_eq!(crate::util::get_status_message(crate::util::ERROR_CUSTOM_MESSAGE), b"Unknown ref format: nothing");

        /* No space left: the position is not advanced when the text is truncated. */
        let mut small = BString::new();
        assert_eq!(format_ref_formats(&formats, &mut small, 4), SUCCESS);
        assert_eq!(small.len(), 3);
    }

    /// Differential test against the C implementation: replays a command file through
    /// `add_ref()` and dumps the database in the format of the C driver.
    /// `TIG_REFDB_CORPUS=<commands> TIG_REFDB_OUT=<output> cargo test refdb::tests::differential -- --ignored`
    #[test]
    #[ignore = "needs map.rs and a corpus (TIG_REFDB_CORPUS / TIG_REFDB_OUT)"]
    fn differential() {
        use std::io::Write;

        let (Ok(corpus), Ok(out)) = (std::env::var("TIG_REFDB_CORPUS"), std::env::var("TIG_REFDB_OUT")) else {
            return;
        };
        let corpus = std::fs::read(corpus).unwrap();
        let mut out = std::io::BufWriter::new(std::fs::File::create(out).unwrap());

        for line in corpus.split(|&c| c == b'\n') {
            let tok: Vec<&[u8]> = line.split(|&c| c == b'\t').collect();

            match tok[0] {
                b"ADD" => {
                    let code = add_ref(tok[1], tok[2], tok[3], tok[4]);
                    out.write_all(&bformat!("ADD %s %s -> %d\n", tok[1], tok[2], code as i32)).unwrap();
                }
                b"LIST" => {
                    out.write_all(&bformat!("LIST %s:", tok[1])).unwrap();
                    for ref_ in foreach_ref_list(tok[1]) {
                        out.write_all(&bformat!(" [%d %s %s]", ref_.type_ as i32, ref_.name, ref_.id)).unwrap();
                    }
                    out.write_all(b"\n").unwrap();
                }
                b"CANON" => {
                    let ref_ = get_canonical_ref(tok[1]);
                    let name: &[u8] = ref_.map_or(b"(none)", |ref_| &ref_.name);
                    out.write_all(&bformat!("CANON %s: %s tag=%d\n", tok[1], name, ref_list_contains_tag(tok[1]) as i32)).unwrap();
                }
                b"ENV" => match get_ref_list(tok[1]) {
                    Some(ref_) => {
                        let mut env = ArgvEnv { tag: b"oldtag".to_vec(), remote: b"oldremote".to_vec(), branch: b"oldbranch".to_vec(), ..ArgvEnv::default() };
                        ref_update_env(&mut env, ref_, crate::string::atoi(tok[2]) != 0);
                        out.write_all(&bformat!(
                            "ENV %s %s: commit=%s refname=%s tag=%s remote=%s branch=%s\n",
                            tok[1], tok[2], env.commit, env.refname, env.tag, env.remote, env.branch
                        ))
                        .unwrap();
                    }
                    None => out.write_all(&bformat!("ENV %s: none\n", tok[1])).unwrap(),
                },
                b"DUMP" => {
                    out.write_all(b"DUMP-BEGIN\n").unwrap();
                    foreach_ref(&mut |ref_| {
                        let next: &[u8] = ref_.next().map_or(b"-", |next| &next.name);
                        out.write_all(&bformat!(
                            "  ref type=%d id=%s valid=%d name=%s next=%s\n",
                            ref_.type_ as i32, ref_.id, ref_.valid as i32, ref_.name, next
                        ))
                        .unwrap();
                        true
                    });
                    out.write_all(b"DUMP-END\n").unwrap();
                    let head: &[u8] = get_ref_head().map_or(b"(none)", |head| &head.name);
                    out.write_all(&bformat!("HEAD %s tags=%d\n", head, refs_contain_tag() as i32)).unwrap();
                }
                _ => {}
            }
        }
    }
}
