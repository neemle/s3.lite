//! The registry of the drives that are local to this node (`globalLocalDrivesMap`, `globalLocalSetDrives` and their
//! mutex `globalLocalDrivesMu` of the Go server), as one value that is handed to the code that needs it instead of three
//! process statics.
//!
//! The map answers "which local drive serves this endpoint" (heal, scanner, MRF, the REST storage server); the set-drive
//! matrix is what a remote caller reaches through the storage REST API (`pool x set x drive`, distributed mode only).
//! Updates of the two must be serialised through [`LocalDrives::mu`], the way Go holds `globalLocalDrivesMu`: a
//! reconnect or a format heal replaces a drive in both. Reads that take one lock only (`snapshot`, `get`) are safe
//! without it.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::Arc;

/// The drives of this node. `Default` is an empty registry (no drive, no set matrix).
#[derive(Default)]
pub struct LocalDrives {
    /// Serialises the updates of `map` and `set_drives` (Go `globalLocalDrivesMu`).
    pub mu: RwLock<()>,
    /// Endpoint string -> local drive (Go `globalLocalDrivesMap`).
    pub map: RwLock<HashMap<String, Arc<dyn StorageAPI>>>,
    /// Pool, set and drive index -> local drive (Go `globalLocalSetDrives`, distributed mode).
    pub set_drives: RwLock<Vec<Vec<Vec<Option<Arc<dyn StorageAPI>>>>>>,
}

impl LocalDrives {
    pub fn new() -> Self {
        Self::default()
    }

    /// A copy of the registered drives (Go `cloneDrives`), in map order, read under `mu`.
    pub fn snapshot(&self) -> Vec<Option<Arc<dyn StorageAPI>>> {
        let _guard = self.mu.read();
        self.map.read().values().map(|d| Some(d.clone())).collect()
    }

    /// The drive behind `endpoint` for a local caller (Go `getStorageViaEndpoint`): the set matrix when it is
    /// populated (distributed mode), else the endpoint map. The drive is returned unguarded.
    pub fn via_endpoint(&self, endpoint: &Endpoint) -> Option<Arc<dyn StorageAPI>> {
        let _guard = self.mu.read();
        let set_drives = self.set_drives.read();
        if set_drives.is_empty() {
            return self.map.read().get(&endpoint.String()).cloned();
        }
        set_drives[endpoint.PoolIdx as usize][endpoint.SetIdx as usize][endpoint.DiskIdx as usize].clone()
    }

    /// The local drive registered for `endpoint` (the endpoint's `String()` form).
    pub fn get(&self, endpoint: &str) -> Option<Arc<dyn StorageAPI>> {
        self.map.read().get(endpoint).cloned()
    }

    /// Whether a local drive is registered for `endpoint`.
    pub fn contains(&self, endpoint: &str) -> bool {
        self.map.read().contains_key(endpoint)
    }

    /// Replaces the whole map (server start of a non distributed setup), serialised through `mu`.
    pub fn replace_map(&self, drives: HashMap<String, Arc<dyn StorageAPI>>) {
        let _guard = self.mu.write();
        *self.map.write() = drives;
    }

    /// Registers a (re)connected local drive: in the map and, when `dist` is set, at its place in the set matrix.
    /// The caller has checked `disk.IsLocal()`. Serialised through `mu`.
    pub fn register(&self, pos: DrivePos, disk: &Arc<dyn StorageAPI>, dist: bool) {
        let _guard = self.mu.write();
        if dist {
            self.set_drives.write()[pos.pool][pos.set][pos.drive] = Some(disk.clone());
        }
        self.map.write().insert(disk.Endpoint().String(), disk.clone());
    }

    /// Empties the map and sizes the set matrix to the layout of the server pools, one `(set count, drives per set)`
    /// pair per pool, every slot empty (the storage REST server registers its drives into it), serialised through `mu`.
    pub fn reset(&self, pools: &[(usize, usize)]) {
        let _guard = self.mu.write();
        *self.map.write() = HashMap::new();
        *self.set_drives.write() = pools.iter().map(|&(sets, drives)| (0..sets).map(|_| (0..drives).map(|_| None).collect()).collect()).collect();
    }

    /// Registers a drive created for `endpoint` in the map and at the place its endpoint names in the set matrix
    /// ([`LocalDrives::reset`] sized it). Serialised through `mu`.
    pub fn register_endpoint(&self, endpoint: &Endpoint, disk: &Arc<dyn StorageAPI>) {
        let _guard = self.mu.write();
        self.map.write().insert(endpoint.String(), disk.clone());
        self.set_drives.write()[endpoint.PoolIdx as usize][endpoint.SetIdx as usize][endpoint.DiskIdx as usize] = Some(disk.clone());
    }

    /// The drive of the set matrix at `pos`, read under `mu`.
    pub fn at(&self, pos: DrivePos) -> Option<Arc<dyn StorageAPI>> {
        let _guard = self.mu.read();
        self.set_drives.read()[pos.pool][pos.set][pos.drive].clone()
    }
}

/// A drive's place in the set matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrivePos {
    pub pool: usize,
    pub set: usize,
    pub drive: usize,
}
