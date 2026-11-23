use std::collections::{BTreeSet, HashSet};
use std::hash::{BuildHasher, Hash};

/// A set type a generated decoder can fill key by key.
pub trait SetSlot<K>: Default {
    fn put(&mut self, key: K);
}

impl<K: Eq + Hash, S: BuildHasher + Default> SetSlot<K> for HashSet<K, S> {
    fn put(&mut self, key: K) {
        self.insert(key);
    }
}

impl<K: Ord> SetSlot<K> for BTreeSet<K> {
    fn put(&mut self, key: K) {
        self.insert(key);
    }
}
