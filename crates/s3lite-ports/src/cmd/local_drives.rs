//! The registry of the drives that are local to this node (`globalLocalDrivesMap`, `globalLocalSetDrives` and their
//! mutex `globalLocalDrivesMu` of the Go server), as one value that is handed to the code that needs it instead of three
//! process statics.
//!
//! The map answers "which local drive serves this endpoint" (heal, scanner, MRF, the REST storage server); the set-drive
//! matrix is what a remote caller reaches through the storage REST API (`pool x set x drive`, distributed mode only).
//! Updates of the two must be serialised through [`LocalDrives::mu`], the way Go holds `globalLocalDrivesMu`: a
//! reconnect or a format heal replaces a drive in both. Reads that take one lock only (`snapshot`, `get`) are safe
//! without it.
#![warn(unused_must_use)]
use crate::ports::storage::StorageAPI;
use crate::ports::tier::WarmBackend;
use s3lite_s3client::pkg::set;
use s3lite_types::cmd::{HTTPRangeSpecMethods, endpoint};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::reloc::iam::snapshot;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::Arc;

/// The drives of the set matrix: `pool x set x drive`, every slot empty until its drive is registered.
#[derive(Default)]
struct SetMatrix(Vec<Vec<Vec<Option<Arc<dyn StorageAPI>>>>>);

impl SetMatrix {
    /// A matrix of the layout of the server pools, one `(set count, drives per set)` pair per pool, every slot empty.
    fn sized(pools: &[(usize, usize)]) -> Self {
        SetMatrix(pools.iter().map(|&(sets, drives)| (0..sets).map(|_| (0..drives).map(|_| None).collect()).collect()).collect())
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The slot at `pos`; None when the matrix has no such place.
    fn slot(&self, pos: DrivePos) -> Option<&Option<Arc<dyn StorageAPI>>> {
        self.0.get(pos.pool)?.get(pos.set)?.get(pos.drive)
    }

    /// Stores `drive` at `pos`; a place the matrix does not have is left alone.
    fn put(&mut self, pos: DrivePos, drive: &Arc<dyn StorageAPI>) {
        if let Some(slot) = self.0.get_mut(pos.pool).and_then(|pool| pool.get_mut(pos.set)).and_then(|set| set.get_mut(pos.drive)) {
            *slot = Some(drive.clone());
        }
    }
}

/// The drives of this node. `Default` is an empty registry (no drive, no set matrix).
#[derive(Default)]
pub struct LocalDrives {
    /// Serialises the updates of `map` and `set_drives` (Go `globalLocalDrivesMu`).
    mu: RwLock<()>,
    /// Endpoint string -> local drive (Go `globalLocalDrivesMap`).
    map: RwLock<HashMap<String, Arc<dyn StorageAPI>>>,
    /// Pool, set and drive index -> local drive (Go `globalLocalSetDrives`, distributed mode).
    set_drives: RwLock<SetMatrix>,
}

impl LocalDrives {
    pub fn new() -> Self {
        Self::default()
    }

    /// A copy of the registered drives (Go `cloneDrives`), in map order, read under `mu`.
    pub fn snapshot(&self) -> Vec<Option<Arc<dyn StorageAPI>>> {
        let _guard = self.mu.read();
        self.map.read().values().map(|drive| Some(drive.clone())).collect()
    }

    /// The drive behind `endpoint` for a local caller (Go `getStorageViaEndpoint`): the set matrix when it is
    /// populated (distributed mode), else the endpoint map. The drive is returned unguarded.
    pub fn via_endpoint(&self, endpoint: &Endpoint) -> Option<Arc<dyn StorageAPI>> {
        let _guard = self.mu.read();
        let set_drives = self.set_drives.read();
        if set_drives.is_empty() {
            return self.map.read().get(&endpoint.string()).cloned();
        }
        set_drives.slot(Self::position_of(endpoint))?.clone()
    }

    // The place of the endpoint in the set matrix (an index that does not fit stays out of range).
    fn position_of(endpoint: &Endpoint) -> DrivePos {
        DrivePos { pool: endpoint.pool_idx as usize, set: endpoint.set_idx as usize, drive: endpoint.disk_idx as usize }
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

    /// Registers a (re)connected local drive: in the map and, when `dist` is set, at its place in the set matrix
    /// (a place the matrix does not have is skipped). The caller has checked `disk.IsLocal()`. Serialised through `mu`.
    pub fn register(&self, pos: DrivePos, disk: &Arc<dyn StorageAPI>, dist: bool) {
        let _guard = self.mu.write();
        if dist {
            self.set_drives.write().put(pos, disk);
        }
        self.map.write().insert(disk.endpoint().string(), disk.clone());
    }

    /// Empties the map and sizes the set matrix to the layout of the server pools, one `(set count, drives per set)`
    /// pair per pool, every slot empty (the storage REST server registers its drives into it), serialised through `mu`.
    pub fn reset(&self, pools: &[(usize, usize)]) {
        let _guard = self.mu.write();
        *self.map.write() = HashMap::new();
        *self.set_drives.write() = SetMatrix::sized(pools);
    }

    /// Registers a drive created for `endpoint` in the map and at the place its endpoint names in the set matrix
    /// ([`LocalDrives::reset`] sized it; a place it does not have is skipped). Serialised through `mu`.
    pub fn register_endpoint(&self, endpoint: &Endpoint, disk: &Arc<dyn StorageAPI>) {
        let _guard = self.mu.write();
        self.map.write().insert(endpoint.string(), disk.clone());
        self.set_drives.write().put(Self::position_of(endpoint), disk);
    }

    /// The drive of the set matrix at `pos`, read under `mu`; None for an empty slot and for a place the matrix does not have.
    pub fn at(&self, pos: DrivePos) -> Option<Arc<dyn StorageAPI>> {
        let _guard = self.mu.read();
        self.set_drives.read().slot(pos)?.clone()
    }
}

/// A drive's place in the set matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrivePos {
    pub pool: usize,
    pub set: usize,
    pub drive: usize,
}
