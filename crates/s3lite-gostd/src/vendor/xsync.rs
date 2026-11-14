//! vendor shim `xsync` (owner: G4) -- stand-in for github.com/puzpuzpuz/xsync/v3.
//!
//! Real working `MapOf` (RwLock<HashMap>). `Range` iterates a snapshot so the callback may freely
//! mutate the map (Delete/Store inside Range is common in the Go callers).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use std::borrow::Borrow;
use std::hash::Hash;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

// ---------------------------------------------------------------------------------------------
// MapOf
// ---------------------------------------------------------------------------------------------

pub struct MapOf<K, V> {
    m: PLRwLock<HashMap<K, V>>,
}

impl<K, V> Default for MapOf<K, V> {
    fn default() -> Self {
        MapOf { m: PLRwLock::new(HashMap::new()) }
    }
}

impl<K: Clone + Eq + Hash, V: Clone> Clone for MapOf<K, V> {
    fn clone(&self) -> Self {
        MapOf { m: PLRwLock::new(self.m.read().clone()) }
    }
}

impl<K: Eq + Hash + std::fmt::Debug, V: std::fmt::Debug> std::fmt::Debug for MapOf<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.m.read().iter()).finish()
    }
}

/// NewMapOf creates a new MapOf instance.
pub fn NewMapOf<K: Eq + Hash, V>() -> MapOf<K, V> {
    MapOf { m: PLRwLock::new(HashMap::new()) }
}

/// NewMapOfPresized creates a new MapOf instance with capacity enough to hold sizeHint entries.
pub fn NewMapOfPresized<K: Eq + Hash, V>(sizeHint: usize) -> MapOf<K, V> {
    MapOf { m: PLRwLock::new(HashMap::with_capacity(sizeHint)) }
}

/// Closure kinds accepted by `Range`: (K, V) -> bool and (&K, &V) -> bool.
pub struct ByVal;
pub struct ByRef;

pub trait RangeFn<K, V, M> {
    fn call_item(&mut self, k: &K, v: &V) -> bool;
}
impl<K: Clone, V: Clone, F: FnMut(K, V) -> bool> RangeFn<K, V, ByVal> for F {
    fn call_item(&mut self, k: &K, v: &V) -> bool {
        (self)(k.clone(), v.clone())
    }
}
impl<K, V, F: FnMut(&K, &V) -> bool> RangeFn<K, V, ByRef> for F {
    fn call_item(&mut self, k: &K, v: &V) -> bool {
        (self)(k, v)
    }
}

impl<K: Eq + Hash + Clone, V: Clone> MapOf<K, V> {
    /// Load returns the value stored in the map for a key, or the zero value if no value is present.
    /// The ok result indicates whether value was found in the map.
    /// Returns `(V, bool)` like Go; use `LoadOpt` for an Option.
    pub fn Load<Q: ?Sized + Hash + Eq>(&self, key: &Q) -> (V, bool)
    where
        K: Borrow<Q>,
        V: Default,
    {
        match self.m.read().get(key) {
            Some(v) => (v.clone(), true),
            None => (V::default(), false),
        }
    }

    /// LoadOpt is Load returning an Option (no Default needed).
    pub fn LoadOpt<Q: ?Sized + Hash + Eq>(&self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        self.m.read().get(key).cloned()
    }

    pub fn Has<Q: ?Sized + Hash + Eq>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.m.read().contains_key(key)
    }

    /// Store sets the value for a key.
    pub fn Store(&self, key: K, value: V) {
        self.m.write().insert(key, value);
    }

    /// LoadOrStore returns the existing value for the key if present. Otherwise, it stores and returns the given value.
    /// The loaded result is true if the value was loaded, false if stored.
    pub fn LoadOrStore(&self, key: K, value: V) -> (V, bool) {
        let mut g = self.m.write();
        if let Some(v) = g.get(&key) {
            return (v.clone(), true);
        }
        g.insert(key, value.clone());
        (value, false)
    }

    /// LoadAndStore returns the existing value for the key if present, while setting the new value for the key.
    pub fn LoadAndStore(&self, key: K, value: V) -> (Option<V>, bool) {
        let old = self.m.write().insert(key, value);
        let loaded = old.is_some();
        (old, loaded)
    }

    /// LoadOrCompute returns the existing value for the key if present. Otherwise, it computes the value using the provided function.
    pub fn LoadOrCompute<F: FnOnce() -> V>(&self, key: K, valueFn: F) -> (V, bool) {
        let mut g = self.m.write();
        if let Some(v) = g.get(&key) {
            return (v.clone(), true);
        }
        let v = valueFn();
        g.insert(key, v.clone());
        (v, false)
    }

    /// Compute either sets the computed new value for the key or deletes the value for the key.
    /// valueFn receives (oldValue, loaded) and returns (newValue, delete).
    /// Returns the actual value and ok=true if the value was stored.
    pub fn Compute<F: FnOnce(V, bool) -> (V, bool)>(&self, key: K, valueFn: F) -> (V, bool)
    where
        V: Default,
    {
        let mut g = self.m.write();
        let (old, loaded) = match g.remove(&key) {
            Some(v) => (v, true),
            None => (V::default(), false),
        };
        let (newV, del) = valueFn(old, loaded);
        if del {
            return (V::default(), false);
        }
        g.insert(key, newV.clone());
        (newV, true)
    }

    /// LoadAndDelete deletes the value for a key, returning the previous value if any.
    pub fn LoadAndDelete<Q: ?Sized + Hash + Eq>(&self, key: &Q) -> (Option<V>, bool)
    where
        K: Borrow<Q>,
    {
        let old = self.m.write().remove(key);
        let loaded = old.is_some();
        (old, loaded)
    }

    /// Delete deletes the value for a key.
    pub fn Delete<Q: ?Sized + Hash + Eq>(&self, key: &Q)
    where
        K: Borrow<Q>,
    {
        self.m.write().remove(key);
    }

    /// Range calls f sequentially for each key and value present in the map. If f returns false, range stops the iteration.
    /// Iterates over a snapshot, so f may modify the map.
    /// f may be `FnMut(K, V) -> bool` or `FnMut(&K, &V) -> bool`.
    pub fn Range<M, F: RangeFn<K, V, M>>(&self, mut f: F) {
        let snap: Vec<(K, V)> = self.m.read().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (k, v) in snap.iter() {
            if !f.call_item(k, v) {
                break;
            }
        }
    }

    /// Clear deletes all keys and values currently stored in the map.
    pub fn Clear(&self) {
        self.m.write().clear();
    }

    /// Size returns current size of the map.
    pub fn Size(&self) -> usize {
        self.m.read().len()
    }

    /// Snapshot helper (not in Go): copy of all entries.
    pub fn Entries(&self) -> Vec<(K, V)> {
        self.m.read().iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }
}

/// Map is xsync.Map (string -> any style) kept for completeness.
pub type Map<K, V> = MapOf<K, V>;
pub fn NewMap<K: Eq + Hash, V>() -> MapOf<K, V> {
    NewMapOf()
}

// ---------------------------------------------------------------------------------------------
// Counter, MPMCQueue, RBMutex, UMPSCQueue (small real versions)
// ---------------------------------------------------------------------------------------------

/// Counter is a striped int64 counter (here: a single atomic).
#[derive(Default)]
pub struct Counter {
    v: AtomicI64,
}

pub fn NewCounter() -> Counter {
    Counter::default()
}

impl Counter {
    pub fn Inc(&self) {
        self.v.fetch_add(1, Ordering::Relaxed);
    }
    pub fn Dec(&self) {
        self.v.fetch_sub(1, Ordering::Relaxed);
    }
    pub fn Add(&self, delta: i64) {
        self.v.fetch_add(delta, Ordering::Relaxed);
    }
    pub fn Value(&self) -> i64 {
        self.v.load(Ordering::Relaxed)
    }
    pub fn Reset(&self) {
        self.v.store(0, Ordering::Relaxed);
    }
}

/// MPMCQueue is a bounded multi-producer multi-consumer queue.
pub struct MPMCQueue<T> {
    q: parking_lot::Mutex<VecDeque<T>>,
    cap: usize,
}

pub fn NewMPMCQueue<T>(capacity: usize) -> MPMCQueue<T> {
    MPMCQueue { q: parking_lot::Mutex::new(VecDeque::with_capacity(capacity)), cap: capacity }
}

impl<T> MPMCQueue<T> {
    /// TryEnqueue inserts the given item into the queue. Does not block; returns false if the queue is full.
    pub fn TryEnqueue(&self, item: T) -> bool {
        let mut g = self.q.lock();
        if g.len() >= self.cap {
            return false;
        }
        g.push_back(item);
        true
    }
    /// TryDequeue retrieves and removes the item from the head of the queue. Does not block.
    pub fn TryDequeue(&self) -> Option<T> {
        self.q.lock().pop_front()
    }
}

/// RBMutex is a reader biased reader/writer mutual exclusion lock (here: a plain RwLock).
#[derive(Default)]
pub struct RBMutex {
    l: parking_lot::RwLock<()>,
}

pub fn NewRBMutex() -> RBMutex {
    RBMutex::default()
}

impl RBMutex {
    pub fn RLock(&self) -> parking_lot::RwLockReadGuard<'_, ()> {
        self.l.read()
    }
    pub fn Lock(&self) -> parking_lot::RwLockWriteGuard<'_, ()> {
        self.l.write()
    }
}
