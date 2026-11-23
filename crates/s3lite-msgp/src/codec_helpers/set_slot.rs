use crate::append::{append_array_header, append_map_header, append_nil};
use crate::error::ArrayError;
use crate::go::Nilable;
use crate::read::{
    is_nil, read_array_header_bytes, read_map_header_bytes, read_map_key_zc, read_nil_bytes, skip,
    unsafe_string,
};
use anyhow::{Error, Result};
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::sync::Arc;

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
