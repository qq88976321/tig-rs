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
//
// The hash table layout is ported from libiberty's hashtab (compat/hashtab.c in tig):
// Copyright (C) 1999-2025 Free Software Foundation, Inc.
// Contributed by Vladimir Makarov (vmakarov@cygnus.com).
// Libiberty is licensed under the GNU Library General Public License, version 2 or later;
// it is used here under the GNU General Public License as section 3 of that license permits.

//! map.c / map.h — string keyed hash map.
//!
//! C stores `void *` values and derives the key from the value through `key_fn`
//! (`DEFINE_STRING_MAP(name, type, key_member, init_size)`).  Here the map is generic over
//! the value type and owns a copy of each key (all keys of a map live NUL-terminated in one
//! buffer, a slot refers to its key by offset, which keeps a slot at 16 bytes for a pointer
//! sized value):
//! `static REFS_BY_ID: Global<StringMap<&'static Ref>> = Global::new(StringMap::new(32));`
//!
//! C builds on libiberty's `hashtab` (`compat/hashtab.c`) with `htab_hash_string()`.  The
//! iteration order of [`string_map_foreach`] follows the hash table layout and is observable
//! through `foreach_ref()`, so this is a faithful port of the parts of hashtab that decide
//! the layout: the hash function, the table of prime sizes, the double hashing probe
//! sequence, the expansion policy and the handling of deleted slots.  Verified against the
//! C implementation (`tests/base_c_diff.rs`).
//!
//! Differences to C that follow from owning the keys:
//! * keys are C strings: a key is cut at its first NUL byte;
//! * a slot handed out by [`string_map_put_to`] is occupied right away (holding
//!   `T::default()`), whereas a C slot stays "empty" until the caller stores a non-NULL
//!   pointer.  C code that stores NULL into a slot (`remove_ref_from_id_map()`) and then
//!   calls `string_map_remove()` finds nothing to remove and leaves a truly empty slot
//!   behind; here the remove finds the entry and leaves a deleted marker.  Lookups give the
//!   same results either way.

use crate::string::cstr;

/// `string_map_key_t`.
#[allow(non_camel_case_types)]
pub type string_map_key_t = u32;

/// `struct string_map`.
pub struct StringMap<T> {
    pub init_size: usize,
    /// Hash table slots (`htab->entries`); empty until the first insertion (`htab == NULL`).
    pub slots: Vec<Slot<T>>,
    /// Number of live + deleted entries (`n_elements`) and deleted entries (`n_deleted`).
    pub n_elements: usize,
    pub n_deleted: usize,
    /// Index into hashtab's prime table.
    pub size_prime_index: usize,
    /// The keys of the used slots, each followed by a NUL.  (Keys of removed entries stay
    /// until the map is cleared.)
    keys: Vec<u8>,
}

/// The key of a used slot: its offset in the map's key buffer.
#[derive(Clone, Copy)]
pub struct KeyRef(u32);

/// `!strcmp(entry_key, key)` for the stored key `entry`.
#[inline]
fn key_equals(keys: &[u8], entry: KeyRef, key: &[u8]) -> bool {
    let stored = &keys[entry.0 as usize..];

    stored.len() > key.len() && stored[key.len()] == 0 && stored[..key.len()] == *key
}

/// The stored key `entry`.
#[inline]
fn key_bytes(keys: &[u8], entry: KeyRef) -> &[u8] {
    cstr(&keys[entry.0 as usize..])
}

/// One hash table slot.
pub enum Slot<T> {
    /// `HTAB_EMPTY_ENTRY`
    Empty,
    /// `HTAB_DELETED_ENTRY`
    Deleted,
    Used(KeyRef, T),
}

impl<T> StringMap<T> {
    /// `DEFINE_STRING_MAP(.., init_size)`.
    pub const fn new(init_size: usize) -> StringMap<T> {
        StringMap { init_size, slots: Vec::new(), n_elements: 0, n_deleted: 0, size_prime_index: 0, keys: Vec::new() }
    }

    /// `htab_elements()`: the number of entries in the map.
    #[inline]
    pub fn len(&self) -> usize {
        self.n_elements - self.n_deleted
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/*
 * compat/hashtab.c
 */

/// `prime_tab[].prime`: primes near powers of two.  (The multiplicative inverses of the C
/// table only speed up the modulo operation.)
pub(crate) static PRIME_TAB: [u32; 30] = [
    7, 13, 31, 61, 127, 251, 509, 1021, 2039, 4093, 8191, 16381, 32749, 65521, 131071, 262139, 524287, 1048573,
    2097143, 4194301, 8388593, 16777213, 33554393, 67108859, 134217689, 268435399, 536870909, 1073741789,
    2147483647, 0xfffffffb,
];

/// The following function returns an index into the above table of the
/// nearest prime number which is greater than N, and near a power of two.
pub(crate) fn higher_prime_index(n: usize) -> usize {
    let mut low = 0;
    let mut high = PRIME_TAB.len();

    while low != high {
        let mid = low + (high - low) / 2;
        if n > PRIME_TAB[mid] as usize {
            low = mid + 1;
        } else {
            high = mid;
        }
    }

    /* If we've run out of primes, abort. */
    if low >= PRIME_TAB.len() || n > PRIME_TAB[low] as usize {
        crate::util::eputs(&bformat!("Cannot find prime bigger than %lu\n", n));
        std::process::abort();
    }

    low
}

/// Compute the primary hash for HASH given HTAB's current size.
#[inline]
fn htab_mod<T>(hash: u32, htab: &StringMap<T>) -> usize {
    (hash % PRIME_TAB[htab.size_prime_index]) as usize
}

/// Compute the secondary hash for HASH given HTAB's current size.
#[inline]
fn htab_mod_m2<T>(hash: u32, htab: &StringMap<T>) -> usize {
    1 + (hash % (PRIME_TAB[htab.size_prime_index] - 2)) as usize
}

fn htab_alloc_entries<T>(size: usize) -> Vec<Slot<T>> {
    let mut entries = Vec::with_capacity(size);

    entries.resize_with(size, || Slot::Empty);
    entries
}

/// `htab_create_alloc(size, ...)`: creates a table with length slightly longer than the
/// given source length.
fn htab_create_alloc<T>(htab: &mut StringMap<T>, size: usize) {
    let size_prime_index = higher_prime_index(size);
    let size = PRIME_TAB[size_prime_index] as usize;

    htab.slots = htab_alloc_entries(size);
    htab.size_prime_index = size_prime_index;
    htab.n_elements = 0;
    htab.n_deleted = 0;
}

/// `htab_empty()`: clears all entries in the given hash table.
fn htab_empty<T>(htab: &mut StringMap<T>) {
    let size = htab.slots.len();

    /* Instead of clearing megabyte, downsize the table. */
    if size > 1024 * 1024 / std::mem::size_of::<*const ()>() {
        let nindex = higher_prime_index(1024 / std::mem::size_of::<*const ()>());
        let nsize = PRIME_TAB[nindex] as usize;

        htab.slots = htab_alloc_entries(nsize);
        htab.size_prime_index = nindex;
    } else {
        for slot in htab.slots.iter_mut() {
            *slot = Slot::Empty;
        }
    }
    htab.n_deleted = 0;
    htab.n_elements = 0;
    htab.keys.clear();
}

/// Similar to htab_find_slot, but without several unwanted side effects:
///  - Does not call htab->eq_f when it finds an existing entry.
///  - Does not change the count of elements/searches/collisions in the
///    hash table.
///
/// This function also assumes there are no deleted entries in the table.
/// HASH is the hash value for the element to be inserted.
fn find_empty_slot_for_expand<T>(htab: &StringMap<T>, hash: u32) -> usize {
    let mut index = htab_mod(hash, htab);
    let size = htab.slots.len();

    if matches!(htab.slots[index], Slot::Empty) {
        return index;
    }

    let hash2 = htab_mod_m2(hash, htab);
    loop {
        index += hash2;
        if index >= size {
            index -= size;
        }

        if matches!(htab.slots[index], Slot::Empty) {
            return index;
        }
    }
}

/// The following function changes size of memory allocated for the
/// entries and repeatedly inserts the table elements.  The occupancy
/// of the table after the call will be about 50%.
fn htab_expand<T>(htab: &mut StringMap<T>) {
    let oindex = htab.size_prime_index;
    let osize = htab.slots.len();
    let elts = htab.len();
    let nindex;
    let nsize;

    /* Resize only when table after removal of unused elements is either
     * too full or too empty. */
    if elts * 2 > osize || (elts * 8 < osize && osize > 32) {
        nindex = higher_prime_index(elts * 2);
        nsize = PRIME_TAB[nindex] as usize;
    } else {
        nindex = oindex;
        nsize = osize;
    }

    let oentries = std::mem::replace(&mut htab.slots, htab_alloc_entries(nsize));
    htab.size_prime_index = nindex;
    htab.n_elements -= htab.n_deleted;
    htab.n_deleted = 0;

    for x in oentries {
        if let Slot::Used(key, value) = x {
            let q = find_empty_slot_for_expand(htab, string_map_hash_helper(key_bytes(&htab.keys, key)));

            htab.slots[q] = Slot::Used(key, value);
        }
    }
}

/// `htab_find_with_hash()`: searches for a hash table entry equal to the given element
/// (the index of its slot).  It cannot be used to insert or delete an element.
fn htab_find_with_hash<T>(htab: &StringMap<T>, key: &[u8], hash: u32) -> Option<usize> {
    let size = htab.slots.len();
    let mut index = htab_mod(hash, htab);

    match &htab.slots[index] {
        Slot::Empty => return None,
        Slot::Used(entry, _) if key_equals(&htab.keys, *entry, key) => return Some(index),
        _ => {}
    }

    let hash2 = htab_mod_m2(hash, htab);
    loop {
        index += hash2;
        if index >= size {
            index -= size;
        }

        match &htab.slots[index] {
            Slot::Empty => return None,
            Slot::Used(entry, _) if key_equals(&htab.keys, *entry, key) => return Some(index),
            _ => {}
        }
    }
}

/// `enum insert_option`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InsertOption {
    NoInsert,
    Insert,
}

/// The result of [`htab_find_slot_with_hash`].
enum FoundSlot {
    /// NULL: not found and not inserting.
    None,
    /// The slot holding an entry equal to the element.
    Existing(usize),
    /// An empty slot (now counted in `n_elements`) for the caller to fill in.
    New(usize),
}

/// `htab_find_slot_with_hash()`: searches for a hash table slot containing an entry
/// equal to the given element.  To delete an entry, call this with
/// insert=NO_INSERT, then call htab_clear_slot on the slot returned
/// (possibly after doing some checks).  To insert an entry, call this
/// with insert=INSERT, then write the value you want into the returned
/// slot.
fn htab_find_slot_with_hash<T>(htab: &mut StringMap<T>, key: &[u8], hash: u32, insert: InsertOption) -> FoundSlot {
    let mut size = htab.slots.len();

    if insert == InsertOption::Insert && size * 3 <= htab.n_elements * 4 {
        htab_expand(htab);
        size = htab.slots.len();
    }

    let mut index = htab_mod(hash, htab);
    let mut first_deleted_slot: Option<usize> = None;

    'found_empty: {
        match &htab.slots[index] {
            Slot::Empty => break 'found_empty,
            Slot::Deleted => first_deleted_slot = Some(index),
            Slot::Used(entry, _) => {
                if key_equals(&htab.keys, *entry, key) {
                    return FoundSlot::Existing(index);
                }
            }
        }

        let hash2 = htab_mod_m2(hash, htab);
        loop {
            index += hash2;
            if index >= size {
                index -= size;
            }

            match &htab.slots[index] {
                Slot::Empty => break 'found_empty,
                Slot::Deleted => {
                    if first_deleted_slot.is_none() {
                        first_deleted_slot = Some(index);
                    }
                }
                Slot::Used(entry, _) => {
                    if key_equals(&htab.keys, *entry, key) {
                        return FoundSlot::Existing(index);
                    }
                }
            }
        }
    }

    /* empty_entry: */
    if insert == InsertOption::NoInsert {
        return FoundSlot::None;
    }

    if let Some(first_deleted_slot) = first_deleted_slot {
        htab.n_deleted -= 1;
        htab.slots[first_deleted_slot] = Slot::Empty;
        return FoundSlot::New(first_deleted_slot);
    }

    htab.n_elements += 1;
    FoundSlot::New(index)
}

/// `htab_clear_slot()`: clears a specified slot in a hash table, returning its value.
fn htab_clear_slot<T>(htab: &mut StringMap<T>, slot: usize) -> Option<T> {
    let old = std::mem::replace(&mut htab.slots[slot], Slot::Deleted);

    htab.n_deleted += 1;
    match old {
        Slot::Used(_, value) => Some(value),
        /* C: abort() */
        _ => unreachable!("htab_clear_slot() on an unused slot"),
    }
}

/// `htab_hash_string()`: hash P as a null-terminated string.
#[inline]
fn htab_hash_string(p: &[u8]) -> u32 {
    let mut r: u32 = 0;

    for &c in p {
        if c == 0 {
            break;
        }
        r = r.wrapping_mul(67).wrapping_add(c as u32).wrapping_sub(113);
    }

    r
}

/*
 * map.c
 */

/// C `string_map_hash_helper` (`htab_hash_string`).
#[inline]
pub fn string_map_hash_helper(key: &[u8]) -> string_map_key_t {
    htab_hash_string(key)
}

#[inline]
fn slot_value<T>(slot: &mut Slot<T>) -> Option<&mut T> {
    match slot {
        Slot::Used(_, value) => Some(value),
        _ => None,
    }
}

/// C `string_map_get(map, key)`.
pub fn string_map_get<'a, T>(map: &'a mut StringMap<T>, key: &[u8]) -> Option<&'a mut T> {
    if !map.slots.is_empty() {
        let key = cstr(key);
        let index = htab_find_with_hash(map, key, htab_hash_string(key))?;

        return slot_value(&mut map.slots[index]);
    }

    None
}

/// C `string_map_get_at(map, key)`: the slot of `key` (C: `void **`), `None` if absent.
pub fn string_map_get_at<'a, T>(map: &'a mut StringMap<T>, key: &[u8]) -> Option<&'a mut T> {
    if !map.slots.is_empty() {
        let key = cstr(key);

        return match htab_find_slot_with_hash(map, key, htab_hash_string(key), InsertOption::NoInsert) {
            FoundSlot::Existing(index) => slot_value(&mut map.slots[index]),
            _ => None,
        };
    }

    None
}

/// `string_map_put_to()` with the value for a new slot produced on demand.
fn string_map_put_slot<'a, T>(map: &'a mut StringMap<T>, key: &[u8], new_value: impl FnOnce() -> T) -> (&'a mut T, bool) {
    if map.slots.is_empty() {
        htab_create_alloc(map, map.init_size);
    }

    let key = cstr(key);
    match htab_find_slot_with_hash(map, key, htab_hash_string(key), InsertOption::Insert) {
        FoundSlot::Existing(index) => (slot_value(&mut map.slots[index]).unwrap(), false),
        FoundSlot::New(index) => {
            assert!(map.keys.len() + key.len() < u32::MAX as usize, "string map keys exceed 4 GB");
            let entry = KeyRef(map.keys.len() as u32);

            map.keys.extend_from_slice(key);
            map.keys.push(0);
            map.slots[index] = Slot::Used(entry, new_value());
            (slot_value(&mut map.slots[index]).unwrap(), true)
        }
        FoundSlot::None => unreachable!(),
    }
}

/// C `string_map_put_to(map, key)`: the slot for `key`, created (C: NULL, here
/// `T::default()`) if absent, for the caller to fill in.
pub fn string_map_put_to<'a, T: Default>(map: &'a mut StringMap<T>, key: &[u8]) -> Option<&'a mut T> {
    Some(string_map_put_slot(map, key, T::default).0)
}

/// C `string_map_put(map, key, value)`: insert or replace; returns the stored value
/// (`None` on allocation failure in C; never here).
pub fn string_map_put<'a, T>(map: &'a mut StringMap<T>, key: &[u8], value: T) -> Option<&'a mut T> {
    let mut value = Some(value);
    let (slot, new) = string_map_put_slot(map, key, || value.take().unwrap());

    if !new {
        *slot = value.take().unwrap();
    }
    Some(slot)
}

/// C `string_map_remove(map, key)`: remove and return the value.
pub fn string_map_remove<T>(map: &mut StringMap<T>, key: &[u8]) -> Option<T> {
    if map.slots.is_empty() {
        return None;
    }

    let key = cstr(key);
    match htab_find_slot_with_hash(map, key, htab_hash_string(key), InsertOption::NoInsert) {
        FoundSlot::Existing(index) => htab_clear_slot(map, index),
        _ => None,
    }
}

/// C `string_map_clear(map)`.
pub fn string_map_clear<T>(map: &mut StringMap<T>) {
    if !map.slots.is_empty() {
        htab_empty(map);
    }
}

/// C `string_map_foreach(map, iterator, data)`: visit every value in hash table order until
/// the closure returns false (`htab_traverse_noresize()`).
pub fn string_map_foreach<T>(map: &mut StringMap<T>, iterator: &mut dyn FnMut(&mut T) -> bool) {
    for slot in map.slots.iter_mut() {
        if let Slot::Used(_, value) = slot {
            if !iterator(value) {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let mut map: StringMap<u32> = StringMap::new(32);

        assert!(string_map_get(&mut map, b"a").is_none());
        assert!(string_map_remove(&mut map, b"a").is_none());
        assert_eq!(string_map_put(&mut map, b"a", 1).copied(), Some(1));
        assert_eq!(map.slots.len(), 61);
        assert_eq!(std::mem::size_of::<Slot<*mut u8>>(), 16);
        assert_eq!(string_map_put(&mut map, b"b", 2).copied(), Some(2));
        assert_eq!(string_map_put(&mut map, b"a", 3).copied(), Some(3));
        assert_eq!(map.len(), 2);
        assert_eq!(string_map_get(&mut map, b"a\0zzz").copied(), Some(3));
        *string_map_put_to(&mut map, b"c").unwrap() += 7;
        *string_map_put_to(&mut map, b"c").unwrap() += 7;
        assert_eq!(string_map_get_at(&mut map, b"c").copied(), Some(14));
        assert_eq!(string_map_remove(&mut map, b"a"), Some(3));
        assert_eq!(string_map_remove(&mut map, b"a"), None);
        assert!(string_map_get(&mut map, b"a").is_none());
        assert_eq!(map.len(), 2);

        let mut sum = 0;
        string_map_foreach(&mut map, &mut |value| {
            sum += *value;
            true
        });
        assert_eq!(sum, 16);

        string_map_clear(&mut map);
        assert!(map.is_empty());
        assert!(string_map_get(&mut map, b"b").is_none());
        assert_eq!(map.slots.len(), 61);
    }

    #[test]
    fn hash() {
        assert_eq!(string_map_hash_helper(b""), 0);
        assert_eq!(string_map_hash_helper(b"a"), (b'a' as u32).wrapping_sub(113));
        assert_eq!(string_map_hash_helper(b"ab"), (b'a' as u32).wrapping_sub(113).wrapping_mul(67).wrapping_add(b'b' as u32).wrapping_sub(113));
        assert_eq!(string_map_hash_helper(b"ab\0c"), string_map_hash_helper(b"ab"));
    }
}
