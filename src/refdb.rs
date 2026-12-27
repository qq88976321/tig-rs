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

//! refdb.c / refdb.h — the reference (branch/tag/remote) database.

use std::hash::Hasher;

use crate::argv::{argv_from_string_no_quotes, Argv, ArgvEnv};
use crate::io::{io_run_load, Io};
use crate::map::string_map_hash_helper;
use crate::repo::{load_repo_head, repo, repo_sizeof_rev};
use crate::string::{
    cstr, getenv, prefixcmp, strchr, strcmp, strcmp_numeric, string_copy_rev, string_ncopy, string_ncopy_do, strncmp, BString, Rev,
};
use crate::tig::{SIZEOF_REV, SIZEOF_STR};
use crate::types::{enum_name_copy, string_enum_compare, ReferenceType, REFERENCE_TYPE_MAP};
use crate::util::{Global, StatusCode, SUCCESS};
use crate::watch::{watch_apply, WatchTrigger, WATCH_HEAD, WATCH_NONE, WATCH_REFS};

/// `struct ref`.  Refs are allocated once, never freed and never moved, so they are handed
/// out as `&'static Ref`; refs for the same commit id are chained through `next`.
/// 64 bytes: a repository with a thousand tags keeps a thousand of these.
pub struct Ref {
    pub next: *mut Ref,
    /// Ref name; tag or head names are shortened.  (C: flexible array member; here the
    /// bytes live NUL-terminated in a name arena, see [`new_ref`].)
    name_ptr: *const u8,
    pub type_: ReferenceType,
    /// Length of the name; `NAME_LEN_LONG` for names that do not fit (measured on demand).
    name_len: u16,
    /// Is the ref still valid?
    pub valid: bool,
    /// Commit SHA1 ID
    pub id: Rev,
}

const NAME_LEN_LONG: u16 = u16::MAX;

impl Ref {
    /// `ref->next`.
    #[inline]
    pub fn next(&self) -> Option<&'static Ref> {
        unsafe { self.next.as_ref() }
    }

    /// `ref->name`.
    #[inline]
    pub fn name(&self) -> &'static [u8] {
        // SAFETY: the name arena is never freed or moved; the name is NUL-terminated.
        unsafe {
            let len = if self.name_len == NAME_LEN_LONG { libc::strlen(self.name_ptr as *const libc::c_char) } else { self.name_len as usize };

            std::slice::from_raw_parts(self.name_ptr, len)
        }
    }
}

impl std::fmt::Debug for Ref {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ref")
            .field("next", &self.next)
            .field("type_", &self.type_)
            .field("id", &self.id)
            .field("valid", &self.valid)
            .field("name", &bstr::BStr::new(self.name()))
            .finish()
    }
}

/// `is_initial_commit()`.
#[inline]
pub fn is_initial_commit() -> bool {
    get_ref_head().is_none()
}

/// `is_head_commit(rev)`.
pub fn is_head_commit(rev: &[u8]) -> bool {
    strcmp(rev, b"HEAD") == 0 || get_ref_head().is_some_and(|head| strncmp(rev, &head.id, repo_sizeof_rev() - 1) == 0)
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

/// One slot of [`IdTable`]: the head of the ref list of one commit id in the low 48 bits
/// (user space addresses fit) and the top 16 bits of the hash of that id above; 0 = free.
#[derive(Clone, Copy, PartialEq, Eq)]
struct IdSlot(u64);

const ID_SLOT_FREE: IdSlot = IdSlot(0);
const ID_SLOT_PTR_BITS: u32 = 48;
const ID_SLOT_PTR_MASK: u64 = (1 << ID_SLOT_PTR_BITS) - 1;

impl IdSlot {
    #[inline]
    fn new(hash: u64, list: *mut Ref) -> IdSlot {
        assert!(list as u64 & !ID_SLOT_PTR_MASK == 0, "ref outside the 48 bit address space");
        IdSlot((hash & !ID_SLOT_PTR_MASK) | list as u64)
    }

    #[inline]
    fn is_free(self) -> bool {
        self.0 == 0
    }

    #[inline]
    fn list(self) -> *mut Ref {
        (self.0 & ID_SLOT_PTR_MASK) as *mut Ref
    }

    /// Can this slot hold an id with the given hash?
    #[inline]
    fn tag_matches(self, hash: u64) -> bool {
        (self.0 ^ hash) & !ID_SLOT_PTR_MASK == 0
    }

    /// The full hash of the id of this (used) slot.
    #[inline]
    fn hash(self) -> u64 {
        id_hash(unsafe { &(*self.list()).id })
    }
}

/// `refs_by_id`: commit id -> list of refs.  Like the C string map it stores only the list
/// head and reads the key (`ref->id`) through it; open addressing with linear probing and
/// 8 byte slots (C: 8 bytes as well; the general purpose hash map needs 56 bytes per id for
/// the inline key).  Lookups that miss (nearly all of them: one per commit of the main
/// view) are decided by the hash bits in the slot without touching the ref.
struct IdTable {
    slots: Vec<IdSlot>,
    len: usize,
}

#[inline]
fn id_hash(id: &[u8]) -> u64 {
    let mut hasher = IdHasher(0);

    hasher.write(id);
    hasher.finish()
}

impl IdTable {
    const fn new() -> IdTable {
        IdTable { slots: Vec::new(), len: 0 }
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn clear(&mut self) {
        self.slots.fill(ID_SLOT_FREE);
        self.len = 0;
    }

    /// The slot index of `id`.
    #[inline(never)]
    fn find(&self, id: &[u8]) -> Option<usize> {
        if self.len == 0 {
            return None;
        }

        let hash = id_hash(id);
        let mask = self.slots.len() - 1;
        let mut index = hash as usize & mask;

        loop {
            let slot = self.slots[index];

            if slot.is_free() {
                return None;
            }
            if slot.tag_matches(hash) && unsafe { &*(*slot.list()).id } == id {
                return Some(index);
            }
            index = (index + 1) & mask;
        }
    }

    /// The ref list of `id` (`NULL` when there is none).
    #[inline(always)]
    fn get(&self, id: &[u8]) -> *mut Ref {
        match self.find(id) {
            Some(index) => self.slots[index].list(),
            None => std::ptr::null_mut(),
        }
    }

    /// Make `list` (not `NULL`; its head carries the id) the ref list of its id.
    fn set(&mut self, list: *mut Ref) {
        let id = unsafe { (*list).id };
        let hash = id_hash(&id);

        if let Some(index) = self.find(&id) {
            self.slots[index] = IdSlot::new(hash, list);
            return;
        }

        if (self.len + 1) * 4 > self.slots.len() * 3 {
            let size = (self.slots.len() * 2).max(16);
            let old = std::mem::replace(&mut self.slots, vec![ID_SLOT_FREE; size]);

            for slot in old {
                if !slot.is_free() {
                    self.insert_new(slot, slot.hash());
                }
            }
        }
        self.insert_new(IdSlot::new(hash, list), hash);
        self.len += 1;
    }

    fn insert_new(&mut self, slot: IdSlot, hash: u64) {
        let mask = self.slots.len() - 1;
        let mut index = hash as usize & mask;

        while !self.slots[index].is_free() {
            index = (index + 1) & mask;
        }
        self.slots[index] = slot;
    }

    /// Remove the entry of `id` and return its ref list (`NULL` when there was none).
    fn remove(&mut self, id: &[u8]) -> *mut Ref {
        let Some(mut hole) = self.find(id) else {
            return std::ptr::null_mut();
        };
        let list = self.slots[hole].list();
        let mask = self.slots.len() - 1;

        /* Backward shift deletion: close the gap so that probe sequences stay intact. */
        let mut next = hole;
        loop {
            self.slots[hole] = ID_SLOT_FREE;
            loop {
                next = (next + 1) & mask;
                let slot = self.slots[next];
                if slot.is_free() {
                    self.len -= 1;
                    return list;
                }
                /* Leave the entry when its home slot lies cyclically in (hole, next]. */
                let home = slot.hash() as usize & mask;
                let stays = if hole <= next { hole < home && home <= next } else { hole < home || home <= next };
                if !stays {
                    break;
                }
            }
            self.slots[hole] = self.slots[next];
            hole = next;
        }
    }
}

/// `refs_by_name`: ref name -> ref.  The iteration order of this table is what
/// `foreach_ref()` exposes (the refs view before sorting), so it is libiberty's `hashtab`
/// as used by C `map.c` -- same hash function, prime sizes, double hashing and expansion
/// policy as [`crate::map`], which is the general (and against C verified) port.  Unlike
/// that one it stores, like C, nothing but the pointer and reads the key through it
/// (`ref->name`): 8 bytes per slot instead of 16 plus a copy of every name.  Refs are
/// never removed from it.
struct NameTable {
    /// `htab->entries`; `NULL` = `HTAB_EMPTY_ENTRY`.  Empty until the first insertion.
    slots: Vec<*mut Ref>,
    /// `htab->n_elements`
    n_elements: usize,
    size_prime_index: usize,
}

impl NameTable {
    const fn new() -> NameTable {
        NameTable { slots: Vec::new(), n_elements: 0, size_prime_index: 0 }
    }

    #[inline]
    fn prime(&self) -> u32 {
        crate::map::PRIME_TAB[self.size_prime_index]
    }

    /// `htab_find_with_hash()` / the probe of `htab_find_slot_with_hash()`: the index of the
    /// slot holding `name`, or of the empty slot that ends its probe sequence.
    #[inline]
    fn probe(&self, name: &[u8], hash: u32) -> (usize, bool) {
        let size = self.slots.len();
        let mut index = (hash % self.prime()) as usize;
        let hash2 = 1 + (hash % (self.prime() - 2)) as usize;

        loop {
            let entry = self.slots[index];

            if entry.is_null() {
                return (index, false);
            }
            if unsafe { (*entry).name() } == name {
                return (index, true);
            }
            index += hash2;
            if index >= size {
                index -= size;
            }
        }
    }

    /// C `string_map_get(&refs_by_name, name)`.
    fn get(&self, name: &[u8]) -> *mut Ref {
        if self.slots.is_empty() {
            return std::ptr::null_mut();
        }
        match self.probe(name, string_map_hash_helper(name)) {
            (index, true) => self.slots[index],
            _ => std::ptr::null_mut(),
        }
    }

    /// `htab_expand()`.
    fn expand(&mut self) {
        let osize = self.slots.len();
        let elts = self.n_elements;

        /* Resize only when table after removal of unused elements is either
         * too full or too empty. */
        if elts * 2 > osize || (elts * 8 < osize && osize > 32) {
            self.size_prime_index = crate::map::higher_prime_index(elts * 2);
        }

        let nsize = self.prime() as usize;
        let oentries = std::mem::replace(&mut self.slots, vec![std::ptr::null_mut(); nsize]);

        for entry in oentries {
            if !entry.is_null() {
                /* find_empty_slot_for_expand() */
                let hash = string_map_hash_helper(unsafe { (*entry).name() });
                let mut index = (hash % self.prime()) as usize;
                let hash2 = 1 + (hash % (self.prime() - 2)) as usize;

                while !self.slots[index].is_null() {
                    index += hash2;
                    if index >= nsize {
                        index -= nsize;
                    }
                }
                self.slots[index] = entry;
            }
        }
    }

    /// C `string_map_put_to(&refs_by_name, name)`: the slot of `name`.  A slot that comes
    /// back `NULL` is new and already counted; the caller stores the ref right away.
    fn put_to(&mut self, name: &[u8]) -> &mut *mut Ref {
        if self.slots.is_empty() {
            /* htab_create_alloc(init_size = 32) */
            self.size_prime_index = crate::map::higher_prime_index(32);
            self.slots = vec![std::ptr::null_mut(); self.prime() as usize];
        }
        if self.slots.len() * 3 <= self.n_elements * 4 {
            self.expand();
        }

        let (index, found) = self.probe(name, string_map_hash_helper(name));

        if !found {
            self.n_elements += 1;
        }
        &mut self.slots[index]
    }

    /// C `string_map_foreach()`: every ref in hash table order until `visit` returns false.
    fn foreach(&self, visit: &mut dyn FnMut(*mut Ref) -> bool) {
        for &entry in &self.slots {
            if !entry.is_null() && !visit(entry) {
                break;
            }
        }
    }
}

/// `static struct ref *refs_head`
static REFS_HEAD: Global<*mut Ref> = Global::new(std::ptr::null_mut());
/// `static size_t refs_tags`
static REFS_TAGS: Global<usize> = Global::new(0);

/// `DEFINE_STRING_MAP(refs_by_name, struct ref *, name, 32)`.  The iteration order of this
/// map is what `foreach_ref()` exposes, so it has to be the C hash table ([`NameTable`]).
static REFS_BY_NAME: Global<NameTable> = Global::new(NameTable::new());

/// `DEFINE_STRING_MAP(refs_by_id, struct ref *, id, 16)`.  Never iterated in C, only looked
/// up (once per commit while loading and drawing), so this is a plain open addressing table;
/// the value is the head of the ref list for that id.
static REFS_BY_ID: Global<IdTable> = Global::new(IdTable::new());

/// The map key of a C string id; `None` when no ref can have that id (ids are stored in
/// `char id[SIZEOF_REV]` cut to the id length of the repository).
#[inline]
fn id_key(id: &[u8]) -> Option<Rev> {
    let id = cstr(id);
    if id.len() > repo_sizeof_rev() - 1 {
        None
    } else {
        Some(Rev::from_bytes(id))
    }
}

pub fn ref_compare(ref1: &Ref, ref2: &Ref) -> i32 {
    if ref1.type_ != ref2.type_ {
        return ref1.type_ as i32 - ref2.type_ as i32;
    }
    strcmp_numeric(ref1.name(), ref2.name())
}

fn ref_canonical_compare(ref1: &Ref, ref2: &Ref) -> i32 {
    let tag_diff = ref_is_tag(ref2) as i32 - ref_is_tag(ref1) as i32;

    if tag_diff != 0 {
        return tag_diff;
    }
    if ref1.type_ != ref2.type_ {
        return ref1.type_ as i32 - ref2.type_ as i32;
    }
    strcmp_numeric(ref1.name(), ref2.name())
}

/// `ref_visitor_fn` minus the `void *data` (capture it); return false to stop.
pub type RefVisitorFn<'a> = &'a mut dyn FnMut(&'static Ref) -> bool;

/// C `foreach_ref_visitor(data, value)`.
#[inline]
fn foreach_ref_visitor(visitor: &mut dyn FnMut(&'static Ref) -> bool, value: *mut Ref) -> bool {
    let ref_: &'static Ref = unsafe { &*value };

    if !ref_.valid {
        return true;
    }
    visitor(ref_)
}

/// C `foreach_ref(visitor, data)`.  NB: C visits in the iteration order of the name hash
/// table (libiberty hashtab with `htab_hash_string`); that order is observable (refs view
/// before sorting), so the port must reproduce it.
pub fn foreach_ref(visitor: RefVisitorFn<'_>) {
    REFS_BY_NAME.get().foreach(&mut |value| foreach_ref_visitor(visitor, value));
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
    unsafe { map.get(&key).as_ref() }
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
        /* The list head is edited in a local and stored when the list is complete (the
         * table reads the id through the head, so it never holds an empty list). */
        let mut head: *mut Ref = REFS_BY_ID.get().get(&(*ref_).id);
        let ref_lists_slot: &mut *mut Ref = &mut head;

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

        REFS_BY_ID.get().set(head);
    }

    SUCCESS
}

fn remove_ref_from_id_map(ref_: *mut Ref) {
    unsafe {
        let map = REFS_BY_ID.get();
        let key = (*ref_).id;
        let mut head = map.get(&key);
        if head.is_null() {
            return;
        }
        let ref_slot: &mut *mut Ref = &mut head;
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

        /* `ref_` still carries the id, whether or not it is the entry's head. */
        if head.is_null() {
            map.remove(&key);
        } else {
            map.set(head);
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
        || ref1.name().first().copied().unwrap_or(0) != ref2.name().first().copied().unwrap_or(0)
}

/// Storage of the refs and their names.  Refs are never freed or moved (see [`Ref`]), so
/// they are carved out of chunks that are leaked when full instead of being allocated one
/// by one (C: one `calloc` per ref with the name appended).
struct RefArena {
    refs: Vec<Ref>,
    names: Vec<u8>,
}

static REF_ARENA: Global<RefArena> = Global::new(RefArena { refs: Vec::new(), names: Vec::new() });

/// C `calloc(1, sizeof(*ref) + namelen)` + `strncpy(ref->name, name, namelen)`: type 0
/// (`REFERENCE_HEAD`), empty id, not valid.
fn new_ref(name: &[u8]) -> *mut Ref {
    let arena = REF_ARENA.get();

    if arena.names.capacity() - arena.names.len() < name.len() + 1 {
        let size = (name.len() + 1).max(if arena.names.capacity() == 0 { 512 } else { 4096 });
        std::mem::forget(std::mem::replace(&mut arena.names, Vec::with_capacity(size)));
    }
    let start = arena.names.len();
    arena.names.extend_from_slice(name);
    arena.names.push(0);
    // SAFETY: the chunk is never reallocated (the capacity was checked) nor freed.
    let name_ptr = unsafe { arena.names.as_ptr().add(start) };
    let name_len = if name.len() < NAME_LEN_LONG as usize { name.len() as u16 } else { NAME_LEN_LONG };

    if arena.refs.len() == arena.refs.capacity() {
        /* At most 16 kB a chunk: stays below the mmap threshold (see main.rs). */
        let size = (arena.refs.capacity() * 2).clamp(16, 256);
        std::mem::forget(std::mem::replace(&mut arena.refs, Vec::with_capacity(size)));
    }
    arena.refs.push(Ref { next: std::ptr::null_mut(), name_ptr, type_: ReferenceType::HEAD, name_len, valid: false, id: Rev::new() });
    // SAFETY: as above, the element stays where it is for the rest of the program.
    unsafe { arena.refs.as_mut_ptr().add(arena.refs.len() - 1) }
}

/// A ref that is not part of the database (C: a `calloc()`ed `struct ref` of the refs view):
/// type 0 (`REFERENCE_HEAD`), empty id, not valid.
pub fn new_detached_ref(name: &[u8]) -> &'static Ref {
    unsafe { &*new_ref(name) }
}

fn add_to_refs(id: &[u8], name: &[u8], opt: &mut RefOpt<'_>) -> StatusCode {
    let mut id = id;
    let mut name = name;
    let mut ref_: *mut Ref;
    let mut type_ = ReferenceType::OTHER;
    let mut ref_slot: Option<&'static mut *mut Ref> = None;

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
        let existing = REFS_BY_NAME.get().get(short);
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
            Some(key) => REFS_BY_ID.get().remove(&key),
            None => std::ptr::null_mut(),
        };
    } else {
        /* The slot stays borrowed until it is filled in below: asking the map twice
         * would count the new element twice (C fills in the `void **` it got). */
        let slot = REFS_BY_NAME.get().put_to(name);

        ref_ = *slot;
        ref_slot = Some(slot);
    }

    if ref_.is_null() {
        /* calloc(): type 0 (REFERENCE_HEAD), empty id, not valid. */
        ref_ = new_ref(name);
        if let Some(slot) = ref_slot {
            *slot = ref_;
        }
    }

    unsafe {
        if strncmp(&(*ref_).id, id, id.len()) != 0 || (*ref_).type_ != type_ {
            opt.changed |= WATCH_REFS;
            let old_id = &(*ref_).id;
            if !old_id.is_empty() {
                remove_ref_from_id_map(ref_);
            }
        }

        (*ref_).valid = true;
        (*ref_).type_ = type_;
        string_ncopy_do(&mut (*ref_).id, repo_sizeof_rev(), id);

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
    REFS_BY_NAME.get().foreach(&mut invalidate_refs);

    /* C: `opt = { repo.upstream, repo.head, WATCH_NONE }` holds pointers into `repo`. */
    let remote: BString = repo().upstream.clone();
    let head: BString = repo().head.clone();
    let mut opt = RefOpt { remote: &remote, head: &head, changed };

    let code = io_run_load(&mut io, &ls_remote_argv, b" \t", &mut |id: &[u8], name: &[u8]| read_ref(id, name, &mut opt));
    if code != SUCCESS {
        return code;
    }

    REFS_BY_NAME.get().foreach(&mut |value| cleanup_refs(&mut opt, value));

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

/// Upstream issue #1260: the tracking remote of each local branch (`branch.<name>.remote`),
/// collected while the git configuration is read.
static BRANCH_REMOTES: Global<Vec<(BString, BString)>> = Global::new(Vec::new());

/// Record `branch.<branch>.remote = <remote>` (an empty value forgets the branch).
pub fn ref_set_branch_remote(branch: &[u8], remote: &[u8]) {
    let remotes = BRANCH_REMOTES.get();

    remotes.retain(|(name, _)| name != branch);
    if !branch.is_empty() && !remote.is_empty() {
        remotes.push((branch.to_vec(), remote.to_vec()));
    }
}

fn ref_branch_remote(branch: &[u8]) -> Option<&'static [u8]> {
    BRANCH_REMOTES.get().iter().find(|(name, _)| name == branch).map(|(_, remote)| &remote[..])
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
    string_ncopy(&mut env.refname, SIZEOF_STR, ref_.name());

    if ref_is_tag(ref_) {
        string_ncopy(&mut env.tag, SIZEOF_STR, ref_.name());
    } else if ref_is_remote(ref_) {
        let Some(sep) = strchr(ref_.name(), b'/') else {
            return;
        };

        string_ncopy(&mut env.remote, SIZEOF_STR, &ref_.name()[..sep]);
        string_ncopy(&mut env.branch, SIZEOF_STR, &ref_.name()[sep + 1..]);
    } else if ref_.type_ == ReferenceType::BRANCH || ref_.type_ == ReferenceType::HEAD {
        string_ncopy(&mut env.branch, SIZEOF_STR, ref_.name());

        /* Upstream issue #1260: %(remote) of a local branch is its tracking remote, not
         * always the default "origin".  Where several refs share a commit (`recurse`),
         * a remote ref of the commit keeps deciding as before. */
        if !recurse || env.remote.is_empty() {
            if let Some(remote) = ref_branch_remote(ref_.name()) {
                string_ncopy(&mut env.remote, SIZEOF_STR, remote);
            }
        }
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

    fn new_ref(type_: ReferenceType, name: &'static [u8]) -> Ref {
        Ref { next: std::ptr::null_mut(), name_ptr: name.as_ptr(), type_, name_len: name.len() as u16, valid: true, id: Rev::new() }
    }

    #[test]
    fn ref_size() {
        assert_eq!(std::mem::size_of::<Ref>(), 64);
        assert_eq!(std::mem::size_of::<IdSlot>(), 8);
    }

    /// The name table against the general string map (the port of C `map.c` that is
    /// verified against C): same contents and, what `foreach_ref()` shows, same order.
    #[test]
    fn name_table() {
        const ROUNDS: usize = if cfg!(miri) { 300 } else { 5000 };
        use crate::map::{string_map_foreach, string_map_get, string_map_put_to, StringMap};

        let mut table = NameTable::new();
        let mut map: StringMap<usize> = StringMap::new(32);
        let mut state = 99u32;
        let mut names: Vec<&'static [u8]> = Vec::new();

        assert!(table.get(b"nothing").is_null());
        for round in 0..ROUNDS {
            state = state.wrapping_mul(1103515245).wrapping_add(12345);
            let name: &'static [u8] = Box::leak(format!("refs/x/{}-v{}.{}", (state >> 4) % 7, (state >> 8) % 60, (state >> 16) % 40).into_bytes().into_boxed_slice());
            let slot = table.put_to(name);

            if slot.is_null() {
                *slot = Box::leak(Box::new(new_ref(ReferenceType::TAG, name)));
                names.push(name);
            }
            let value = string_map_put_to(&mut map, name).unwrap();
            if *value == 0 {
                *value = *slot as usize;
            }
            assert_eq!(*value, *slot as usize);

            if round % 97 == 0 || round == ROUNDS - 1 {
                let mut in_table: Vec<usize> = Vec::new();
                let mut in_map: Vec<usize> = Vec::new();

                table.foreach(&mut |ref_| {
                    in_table.push(ref_ as usize);
                    true
                });
                string_map_foreach(&mut map, &mut |value| {
                    in_map.push(*value);
                    true
                });
                assert_eq!(in_table, in_map);
                assert_eq!(in_table.len(), names.len());
                for name in &names {
                    assert_eq!(table.get(name) as usize, *string_map_get(&mut map, name).unwrap());
                }
                assert!(table.get(b"refs/x/none").is_null());
            }
        }
        assert!(names.len() > ROUNDS / 2);
    }

    /// The id table against a model (`HashMap`), with enough churn to exercise growth and
    /// the backward shift deletion.
    #[test]
    fn id_table() {
        let mut refs: Vec<Ref> = (0..600)
            .map(|n| {
                let mut ref_ = new_ref(ReferenceType::BRANCH, b"x");
                ref_.id = Rev::from_bytes(format!("{:040x}", (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)).as_bytes());
                ref_
            })
            .collect();
        let ptrs: Vec<*mut Ref> = refs.iter_mut().map(|ref_| ref_ as *mut Ref).collect();
        let mut table = IdTable::new();
        let mut model: std::collections::HashMap<Vec<u8>, *mut Ref> = std::collections::HashMap::new();
        let mut state = 12345u32;
        let check = |table: &IdTable, model: &std::collections::HashMap<Vec<u8>, *mut Ref>| {
            assert_eq!(table.len, model.len());
            for &ptr in &ptrs {
                let id = unsafe { (*ptr).id };
                assert_eq!(table.get(&id), model.get(&id[..]).copied().unwrap_or(std::ptr::null_mut()));
            }
        };

        assert!(table.get(b"0123").is_null());
        for round in 0..if cfg!(miri) { 600 } else { 6000 } {
            state = state.wrapping_mul(1103515245).wrapping_add(12345);
            let ptr = ptrs[(state >> 8) as usize % ptrs.len()];
            let id = unsafe { (*ptr).id };

            if (state >> 5).is_multiple_of(3) {
                assert_eq!(table.remove(&id), model.remove(&id[..]).unwrap_or(std::ptr::null_mut()));
            } else {
                table.set(ptr);
                model.insert(id.to_vec(), ptr);
            }
            if round % 500 == 0 {
                check(&table, &model);
            }
        }
        check(&table, &model);
        table.clear();
        assert!(table.is_empty());
        assert!(table.get(unsafe { &(*ptrs[0]).id }).is_null());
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
                        out.write_all(&bformat!(" [%d %s %s]", ref_.type_ as i32, ref_.name(), ref_.id)).unwrap();
                    }
                    out.write_all(b"\n").unwrap();
                }
                b"CANON" => {
                    let ref_ = get_canonical_ref(tok[1]);
                    let name: &[u8] = ref_.map_or(b"(none)", |ref_| ref_.name());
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
                        let next: &[u8] = ref_.next().map_or(b"-", |next| next.name());
                        out.write_all(&bformat!(
                            "  ref type=%d id=%s valid=%d name=%s next=%s\n",
                            ref_.type_ as i32, ref_.id, ref_.valid as i32, ref_.name(), next
                        ))
                        .unwrap();
                        true
                    });
                    out.write_all(b"DUMP-END\n").unwrap();
                    let head: &[u8] = get_ref_head().map_or(b"(none)", |head| head.name());
                    out.write_all(&bformat!("HEAD %s tags=%d\n", head, refs_contain_tag() as i32)).unwrap();
                }
                _ => {}
            }
        }
    }
}
