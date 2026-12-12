use std::collections::HashMap;

// xsync.MapOf
pub struct MapOf<K, V> {
    pub entries: parking_lot::RwLock<HashMap<K, V>>,
}

impl<K: std::hash::Hash + Eq + Clone, V: Clone> MapOf<K, V> {
pub(crate) fn new_map_of_presized(n: usize) -> MapOf<K, V> {
        MapOf { entries: parking_lot::RwLock::new(HashMap::with_capacity(n)) }
    }

pub fn load(&self, k: &K) -> Option<V> {
        self.entries.read().get(k).cloned()
    }

pub(crate) fn insert(&self, k: K, value: V) {
        self.entries.write().insert(k, value);
    }

pub(crate) fn load_or_compute(&self, k: K, f: impl FnOnce() -> V) -> (V, bool) {
        let mut guard = self.entries.write();
        if let Some(existing) = guard.get(&k) {
            return (existing.clone(), true);
        }
        let value = f();
        guard.insert(k, value.clone());
        (value, false)
    }

pub(crate) fn load_and_delete(&self, k: &K) -> (Option<V>, bool) {
        let value = self.entries.write().remove(k);
        let loaded = value.is_some();
        (value, loaded)
    }

pub fn delete(&self, k: &K) {
        self.entries.write().remove(k);
    }

// Calls `f` for a snapshot of the entries.
    pub(crate) fn range(&self, mut f: impl FnMut(&K, &V)) {
        let snap: Vec<(K, V)> = self.entries.read().iter().map(|(k, value)| (k.clone(), value.clone())).collect();
        for (k, value) in snap.iter() {
            f(k, value);
        }
    }

// Removes and returns all values in one step: an entry added meanwhile is not among them and stays.
    pub(crate) fn take_all(&self) -> Vec<V> {
        self.entries.write().drain().map(|(_, value)| value).collect()
    }

pub fn clear(&self) {
        self.entries.write().clear();
    }

pub fn size(&self) -> usize {
        self.entries.read().len()
    }
}
