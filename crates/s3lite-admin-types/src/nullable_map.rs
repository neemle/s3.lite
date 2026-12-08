//! `WireMap` - a map as encoding/json sees it: nil (`null`) is not the same as empty (`{}`).
//!
//! The admin responses are the reference structs whose map fields stay nil until the handler `make`s them, so a response
//! built from a code path that never touched a field prints `null`, one that made it prints `{}`. `WireMap::default()` is
//! the nil map, `WireMap::make()` the empty non-nil one; mutating through `DerefMut` makes the map (the reference panics on
//! a nil-map write, the port is lenient). Serialization sorts the keys like encoding/json does.
use serde::de::{Deserialize, Deserializer};
use serde::ser::{Serialize, SerializeMap, Serializer};
use std::collections::HashMap;
use std::hash::Hash;
use std::ops::{Deref, DerefMut};

#[derive(Clone, Debug)]
pub struct WireMap<K, V> {
    map: HashMap<K, V>,
    nil: bool,
}

impl<K, V> Default for WireMap<K, V> {
    fn default() -> Self {
        WireMap { map: HashMap::new(), nil: true }
    }
}

impl<K, V> WireMap<K, V> {
    /// make - `make(map[K]V)`: empty and not nil.
    pub fn make() -> Self {
        WireMap { map: HashMap::new(), nil: false }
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

impl<K, V> Deref for WireMap<K, V> {
    type Target = HashMap<K, V>;
    fn deref(&self) -> &HashMap<K, V> {
        &self.map
    }
}

impl<K, V> DerefMut for WireMap<K, V> {
    fn deref_mut(&mut self) -> &mut HashMap<K, V> {
        self.nil = false;
        &mut self.map
    }
}

impl<K, V> From<HashMap<K, V>> for WireMap<K, V> {
    fn from(map: HashMap<K, V>) -> Self {
        WireMap { map, nil: false }
    }
}

impl<K: Eq + Hash, V: PartialEq> PartialEq for WireMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.map == other.map
    }
}

impl<K: Eq + Hash, V> FromIterator<(K, V)> for WireMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(it: I) -> Self {
        WireMap { map: it.into_iter().collect(), nil: false }
    }
}

impl<K, V> IntoIterator for WireMap<K, V> {
    type Item = (K, V);
    type IntoIter = std::collections::hash_map::IntoIter<K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.map.into_iter()
    }
}

impl<'a, K, V> IntoIterator for &'a WireMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = std::collections::hash_map::Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.map.iter()
    }
}

impl<K: Serialize + Ord + Eq + Hash, V: Serialize> Serialize for WireMap<K, V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.nil {
            return serializer.serialize_none();
        }
        let mut keys: Vec<&K> = self.map.keys().collect();
        keys.sort();
        let mut map = serializer.serialize_map(Some(keys.len()))?;
        for k in keys {
            map.serialize_entry(k, &self.map[k])?;
        }
        map.end()
    }
}

impl<'de, K: Deserialize<'de> + Eq + Hash, V: Deserialize<'de>> Deserialize<'de> for WireMap<K, V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Option::<HashMap<K, V>>::deserialize(deserializer)? {
            Some(map) => WireMap { map, nil: false },
            None => WireMap::default(),
        })
    }
}

/// null_if_empty_vec - a slice that is only ever appended to is nil (`null`) until the first element: serialize the
/// empty Vec of such a field as `null`.
pub fn null_if_empty_vec<T: Serialize, S: Serializer>(value: &Vec<T>, serializer: S) -> Result<S::Ok, S::Error> {
    if value.is_empty() {
        serializer.serialize_none()
    } else {
        value.serialize(serializer)
    }
}

/// vec_null_ok - the decoding counterpart: `null` is the empty Vec.
pub fn vec_null_ok<'de, T: Deserialize<'de>, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}
