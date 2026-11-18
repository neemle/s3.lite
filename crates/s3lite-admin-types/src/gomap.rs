//! `GoMap` - a Go map as encoding/json sees it: nil (`null`) is not the same as empty (`{}`).
//!
//! The admin responses are Go structs whose map fields stay nil until the handler `make`s them, so a response built from
//! a code path that never touched a field prints `null`, one that made it prints `{}`. `GoMap::default()` is the nil map,
//! `GoMap::make()` the empty non-nil one; mutating through `DerefMut` makes the map (Go panics on a nil-map write, the
//! port is lenient). Serialization sorts the keys like encoding/json does.
use serde::de::{Deserialize, Deserializer};
use serde::ser::{Serialize, SerializeMap, Serializer};
use std::collections::HashMap;
use std::hash::Hash;
use std::ops::{Deref, DerefMut};

#[derive(Clone, Debug)]
pub struct GoMap<K, V> {
    m: HashMap<K, V>,
    nil: bool,
}

impl<K, V> Default for GoMap<K, V> {
    fn default() -> Self {
        GoMap { m: HashMap::new(), nil: true }
    }
}

impl<K, V> GoMap<K, V> {
    /// make - `make(map[K]V)`: empty and not nil.
    pub fn make() -> Self {
        GoMap { m: HashMap::new(), nil: false }
    }

    /// nil - the nil map (`null`).
    pub fn nil() -> Self {
        Self::default()
    }

    /// is_nil - `m == nil`.
    pub fn is_nil(&self) -> bool {
        self.nil
    }
}

impl<K, V> Deref for GoMap<K, V> {
    type Target = HashMap<K, V>;
    fn deref(&self) -> &HashMap<K, V> {
        &self.m
    }
}

impl<K, V> DerefMut for GoMap<K, V> {
    fn deref_mut(&mut self) -> &mut HashMap<K, V> {
        self.nil = false;
        &mut self.m
    }
}

impl<K, V> From<HashMap<K, V>> for GoMap<K, V> {
    fn from(map: HashMap<K, V>) -> Self {
        GoMap { m: map, nil: false }
    }
}

impl<K: Eq + Hash, V: PartialEq> PartialEq for GoMap<K, V> {
    fn eq(&self, o: &Self) -> bool {
        self.m == o.m
    }
}

impl<K: Eq + Hash, V> FromIterator<(K, V)> for GoMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(it: I) -> Self {
        GoMap { m: it.into_iter().collect(), nil: false }
    }
}

impl<K, V> IntoIterator for GoMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::collections::hash_map::IntoIter<K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.m.into_iter()
    }
}

impl<'a, K, V> IntoIterator for &'a GoMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = std::collections::hash_map::Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.m.iter()
    }
}

impl<K: Serialize + Ord + Eq + Hash, V: Serialize> Serialize for GoMap<K, V> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.nil {
            return s.serialize_none();
        }
        let mut keys: Vec<&K> = self.m.keys().collect();
        keys.sort();
        let mut map = s.serialize_map(Some(keys.len()))?;
        for k in keys {
            map.serialize_entry(k, &self.m[k])?;
        }
        map.end()
    }
}

impl<'de, K: Deserialize<'de> + Eq + Hash, V: Deserialize<'de>> Deserialize<'de> for GoMap<K, V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Option::<HashMap<K, V>>::deserialize(deserializer)? {
            Some(m) => GoMap { m, nil: false },
            None => GoMap::default(),
        })
    }
}

/// null_if_empty_vec - a Go slice that is only ever appended to is nil (`null`) until the first element: serialize the
/// empty Vec of such a field as `null`.
pub fn null_if_empty_vec<T: Serialize, S: Serializer>(v: &Vec<T>, s: S) -> Result<S::Ok, S::Error> {
    if v.is_empty() {
        s.serialize_none()
    } else {
        v.serialize(s)
    }
}

/// vec_null_ok - the decoding counterpart: `null` is the empty Vec.
pub fn vec_null_ok<'de, T: Deserialize<'de>, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}
