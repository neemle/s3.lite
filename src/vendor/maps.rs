//! vendor shim `maps` (owner: G1) -- Go `maps` package (generic over HashMap / BTreeMap / IndexMap).
//!
//! Go's iterator-returning `Keys`/`Values` return `Vec`s here (iteration order is the map's own).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::hash::Hash;

/// Copy copies all key/value pairs in src adding them to dst. When a key in src is already
/// present in dst, the value in dst will be overwritten by the value associated with the key in src.
pub fn Copy<D, S, K, V>(dst: &mut D, src: &S)
where
    D: Extend<(K, V)>,
    for<'a> &'a S: IntoIterator<Item = (&'a K, &'a V)>,
    K: Clone,
    V: Clone,
{
    dst.extend(src.into_iter().map(|(k, v)| (k.clone(), v.clone())));
}

/// Clone returns a copy of m. This is a shallow clone: the new keys and values are set using ordinary assignment.
pub fn Clone<M: std::clone::Clone>(m: &M) -> M {
    m.clone()
}

/// Keys returns the keys of the map m (Go returns an iterator).
pub fn Keys<'a, K: std::clone::Clone + 'a, V: 'a, M>(m: &'a M) -> Vec<K>
where
    &'a M: IntoIterator<Item = (&'a K, &'a V)>,
{
    m.into_iter().map(|(k, _)| k.clone()).collect()
}

/// Values returns the values of the map m (Go returns an iterator).
pub fn Values<'a, K: 'a, V: std::clone::Clone + 'a, M>(m: &'a M) -> Vec<V>
where
    &'a M: IntoIterator<Item = (&'a K, &'a V)>,
{
    m.into_iter().map(|(_, v)| v.clone()).collect()
}

/// Equal reports whether two maps contain the same key/value pairs. Values are compared using ==.
pub fn Equal<K: Eq + Hash, V: PartialEq>(m1: &HashMap<K, V>, m2: &HashMap<K, V>) -> bool {
    if m1.len() != m2.len() {
        return false;
    }
    for (k, v1) in m1 {
        match m2.get(k) {
            Some(v2) if v1 == v2 => {}
            _ => return false,
        }
    }
    true
}

/// EqualFunc is like Equal, but compares values using eq. Keys are still compared with ==.
pub fn EqualFunc<K: Eq + Hash, V1, V2>(m1: &HashMap<K, V1>, m2: &HashMap<K, V2>, eq: impl Fn(&V1, &V2) -> bool) -> bool {
    if m1.len() != m2.len() {
        return false;
    }
    for (k, v1) in m1 {
        match m2.get(k) {
            Some(v2) if eq(v1, v2) => {}
            _ => return false,
        }
    }
    true
}

/// DeleteFunc deletes any key/value pairs from m for which del returns true.
pub fn DeleteFunc<K: Eq + Hash, V>(m: &mut HashMap<K, V>, mut del: impl FnMut(&K, &V) -> bool) {
    m.retain(|k, v| !del(k, v));
}

/// Insert adds the key-value pairs from seq to m (the sequence is any iterator of pairs).
pub fn Insert<D, K, V>(m: &mut D, seq: impl IntoIterator<Item = (K, V)>)
where
    D: Extend<(K, V)>,
{
    m.extend(seq);
}

/// Collect collects key-value pairs from seq into a new map and returns it.
pub fn Collect<K: Eq + Hash, V>(seq: impl IntoIterator<Item = (K, V)>) -> HashMap<K, V> {
    seq.into_iter().collect()
}
