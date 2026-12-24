//! map.c / map.h — string keyed hash map.
//!
//! C stores `void *` values and derives the key from the value through `key_fn`
//! (`DEFINE_STRING_MAP(name, type, key_member, init_size)`).  Here the map is generic over
//! the value type and owns a copy of each key:
//! `static REFS_BY_ID: Global<StringMap<&'static Ref>> = Global::new(StringMap::new(32));`
//!
//! C builds on libiberty's `hashtab` with `htab_hash_string()`.  The iteration order of
//! [`string_map_foreach`] follows the hash table layout and is observable through
//! `foreach_ref()`, so an implementation must either reproduce hashtab's layout (hash
//! function, prime sizes, double hashing probe sequence, growth policy) or the callers must
//! not depend on the order.  The fields below are a suggestion; the internals belong to the
//! module owner.

use crate::string::BString;

/// `string_map_key_t`.
#[allow(non_camel_case_types)]
pub type string_map_key_t = u32;

/// `struct string_map`.
pub struct StringMap<T> {
    pub init_size: usize,
    /// Hash table slots (`htab`): `None` = empty; deleted slots are tombstones in C.
    pub slots: Vec<Slot<T>>,
    /// Number of live + deleted entries (`n_elements`) and deleted entries (`n_deleted`).
    pub n_elements: usize,
    pub n_deleted: usize,
    /// Index into hashtab's prime table.
    pub size_prime_index: usize,
}

/// One hash table slot.
pub enum Slot<T> {
    Empty,
    Deleted,
    Used(BString, T),
}

impl<T> StringMap<T> {
    /// `DEFINE_STRING_MAP(.., init_size)`.
    pub const fn new(init_size: usize) -> StringMap<T> {
        StringMap { init_size, slots: Vec::new(), n_elements: 0, n_deleted: 0, size_prime_index: 0 }
    }
}

/// C `string_map_hash_helper` (`htab_hash_string`).
pub fn string_map_hash_helper(key: &[u8]) -> string_map_key_t {
    todo!("string_map_hash_helper")
}

/// C `string_map_get(map, key)`.
pub fn string_map_get<'a, T>(map: &'a mut StringMap<T>, key: &[u8]) -> Option<&'a mut T> {
    todo!("string_map_get")
}

/// C `string_map_put(map, key, value)`: insert or replace; returns the stored value
/// (`None` on allocation failure in C; never here).
pub fn string_map_put<'a, T>(map: &'a mut StringMap<T>, key: &[u8], value: T) -> Option<&'a mut T> {
    todo!("string_map_put")
}

/// C `string_map_remove(map, key)`: remove and return the value.
pub fn string_map_remove<T>(map: &mut StringMap<T>, key: &[u8]) -> Option<T> {
    todo!("string_map_remove")
}

/// C `string_map_clear(map)`.
pub fn string_map_clear<T>(map: &mut StringMap<T>) {
    todo!("string_map_clear")
}

/// C `string_map_foreach(map, iterator, data)`: visit every value in hash table order until
/// the closure returns false.
pub fn string_map_foreach<T>(map: &mut StringMap<T>, iterator: &mut dyn FnMut(&mut T) -> bool) {
    todo!("string_map_foreach")
}

/// C `string_map_get_at(map, key)`: the slot of `key` (C: `void **`), `None` if absent.
pub fn string_map_get_at<'a, T>(map: &'a mut StringMap<T>, key: &[u8]) -> Option<&'a mut T> {
    todo!("string_map_get_at")
}

/// C `string_map_put_to(map, key)`: the slot for `key`, created (C: NULL, here
/// `T::default()`) if absent, for the caller to fill in.
pub fn string_map_put_to<'a, T: Default>(map: &'a mut StringMap<T>, key: &[u8]) -> Option<&'a mut T> {
    todo!("string_map_put_to")
}
