use std::sync::Arc;
use s3lite_service_core::cmd::DEFAULT_MONITOR_CONNECT_ENDPOINT_INTERVAL;
use serde::Deserialize;
use s3lite_ports::cmd::DrivePos;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::ErasureSets;
use s3lite_erasure::cmd::FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1;
use s3lite_erasure::cmd::FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V2;
use s3lite_erasure::cmd::FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3;
use s3lite_erasure::cmd::FormatErasureV3;
use std::collections::HashMap;
use std::collections::HashSet;
use s3lite_namespace_locks::NsLockMap;
use s3lite_service_core::cmd::ObjectLayerDeps;
use s3lite_types::cmd::PoolEndpoints;
use anyhow::Result;
use serde::Serialize;
use s3lite_service_core::cmd::SetsDsyncLockers;
use s3lite_types::cmd::StorageError;
use s3lite_types::cmd::StorageInfo;
use s3lite_service_core::cmd::boot_log_if;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_storage_host::new_lock_api;
use s3lite_namespace_locks::new_ns_lock;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_dsync;
use crate::internal::logger;
use parking_lot::RwLock as RWMutex;
use siphasher::sip::SipHasher24;
use std::hash::Hasher;

// The layout of one pool that new_erasure_sets builds its sets from.
pub struct ErasureSetsInit {
    pub endpoints: PoolEndpoints,
    pub storage_disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub format: FormatErasureV3,
    pub default_parity_count: usize,
    pub pool_index: usize,
}

impl ErasureSetsInit {
    fn set_count(&self) -> usize {
        self.format.erasure.sets.len()
    }

    fn set_drive_count(&self) -> usize {
        self.format.erasure.sets[0].len()
    }

    // One locker per endpoint host and per erasure set.
    fn lockers(&self, deps: &ObjectLayerDeps) -> SetsDsyncLockers {
        let mut lockers_by_host: HashMap<String, Arc<dyn dsync::NetLocker>> = HashMap::new();
        for endpoint in self.endpoints.endpoints.iter() {
            lockers_by_host.entry(endpoint.host.clone())
                .or_insert_with(|| new_lock_api(deps.app, endpoint.clone(), deps.rpc.as_ref(), deps.lock_server));
        }

        let set_drive_count = self.set_drive_count();
        (0..self.set_count()).map(|set_index| {
            let mut hosts = HashSet::new();
            self.endpoints.endpoints[set_index * set_drive_count..(set_index + 1) * set_drive_count].iter()
                .filter(|endpoint| hosts.insert(&endpoint.host))
                .map(|endpoint| lockers_by_host[&endpoint.host].clone())
                .collect()
        }).collect()
    }

    // The drive of a position, or, in a distributed setup, the local drive that is registered for it.
    fn drive_at(&self, set_index: usize, drive_index: usize, deps: &ObjectLayerDeps) -> Option<Arc<dyn StorageAPI>> {
        let disk = self.storage_disks[set_index * self.set_drive_count() + drive_index].clone()?;
        if disk.is_local() && deps.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
            let local_disk = deps.drives.at(DrivePos { pool: self.pool_index, set: set_index, drive: drive_index })?;
            let _ = disk.close(); // Go ignores the returned error
            return Some(local_disk);
        }
        Some(disk)
    }

    // The drives that are formatted, at their positions.
    fn formatted_drives(&self, ctx: &Ctx, deps: &ObjectLayerDeps) -> Vec<Vec<Option<Arc<dyn StorageAPI>>>> {
        (0..self.set_count()).map(|set_index| {
            (0..self.set_drive_count())
                .map(|drive_index| self.drive_at(set_index, drive_index, deps).filter(|disk| is_formatted(ctx, disk.as_ref())))
                .collect()
        }).collect()
    }

    // The erasure objects of a set read the drives, lockers and endpoints of the sets (which own them) through weak references.
    fn erasure_objects(&self, set_index: usize, sets: &std::sync::Weak<ErasureSets>, ns_mutex: &Arc<NsLockMap>, deps: &Arc<ObjectLayerDeps>) -> Arc<ErasureObjects> {
        let (for_disks, for_lockers, for_endpoints, for_endpoint_strings) = (sets.clone(), sets.clone(), sets.clone(), sets.clone());
        Arc::new(ErasureObjects {
            set_index,
            pool_index: self.pool_index,
            set_drive_count: self.set_drive_count(),
            default_parity_count: self.default_parity_count,
            get_disks: Arc::new(move || for_disks.upgrade().unwrap().get_disks(set_index)()),
            get_lockers: Arc::new(move || for_lockers.upgrade().unwrap().get_lockers(set_index)()),
            get_endpoints: Arc::new(move || for_endpoints.upgrade().unwrap().get_endpoints(set_index)()),
            get_endpoint_strings: Arc::new(move || for_endpoint_strings.upgrade().unwrap().get_endpoint_strings(set_index)()),
            ns_mutex: ns_mutex.clone(),
            deps: deps.clone(),
        })
    }

    fn into_erasure_sets(self, ctx: &Ctx, deps: &Arc<ObjectLayerDeps>) -> Arc<ErasureSets> {
        let erasure_disks = self.formatted_drives(ctx, deps);
        let erasure_lockers = self.lockers(deps);
        let ns_mutex = new_ns_lock(deps.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst));
        let deployment_id = *uuid::Uuid::parse_str(&self.format.format_meta_v1.id).expect("uuid.MustParse").as_bytes();

        Arc::new_cyclic(|weak| ErasureSets {
            // Initialize erasure objects for each set (getters upgrade the weak self reference).
            sets: (0..self.set_count()).map(|set_index| self.erasure_objects(set_index, weak, &ns_mutex, deps)).collect(),
            erasure_disks_mu: RWMutex::new(()),
            erasure_disks: RWMutex::new(erasure_disks),
            erasure_lockers,
            erasure_lock_owner: deps.rt.local_node_name.read().clone(),
            endpoint_strings: self.endpoints.endpoints.iter().map(|endpoint| endpoint.string()).collect(),
            set_count: self.set_count(),
            set_drive_count: self.set_drive_count(),
            default_parity_count: self.default_parity_count,
            distribution_algo: self.format.erasure.distribution_algo.clone(),
            deployment_id,
            pool_index: self.pool_index,
            endpoints: self.endpoints,
            format: self.format,
            last_connect_disks_op_time: parking_lot::Mutex::new(None),
            deps: deps.clone(),
        })
    }
}

// Whether the drive has an id, that is a format: an unformatted drive is not an error.
fn is_formatted(ctx: &Ctx, disk: &dyn StorageAPI) -> bool {
    match disk.get_disk_id() {
        Ok(disk_id) => !disk_id.is_empty(),
        Err(error) => {
            if !s3lite_errkit::has(&error, &StorageError::UnformattedDisk) {
                boot_log_if(ctx, &error, &[]);
            }
            false
        }
    }
}

// Initialize new set of erasure coded sets.
pub async fn new_erasure_sets(ctx: &Ctx, init: ErasureSetsInit, deps: Arc<ObjectLayerDeps>) -> Result<Arc<ErasureSets>> {
    let erasure_sets = init.into_erasure_sets(ctx, &deps);

    // start cleanup stale uploads go-routine.
    let stale_uploads = (erasure_sets.clone(), ctx.clone());
    spawn_supervised("stale uploads cleanup", ctx.to_token(), move || {
        let (erasure_sets, ctx) = stale_uploads.clone();
        async move { erasure_sets.cleanup_stale_uploads(&ctx).await }
    });

    // start cleanup of deleted objects.
    let deleted_objects = (erasure_sets.clone(), ctx.clone());
    spawn_supervised("deleted objects cleanup", ctx.to_token(), move || {
        let (erasure_sets, ctx) = deleted_objects.clone();
        async move { erasure_sets.cleanup_deleted_objects(&ctx).await }
    });

    // Start the disk monitoring and connect routine.
    if !deps.rt.is_testing.load(std::sync::atomic::Ordering::SeqCst) {
        let monitor = (erasure_sets.clone(), ctx.clone());
        spawn_supervised("monitor and connect endpoints", ctx.to_token(), move || {
            let (erasure_sets, ctx) = monitor.clone();
            erasure_sets.monitor_and_connect_endpoints(ctx, DEFAULT_MONITOR_CONNECT_ENDPOINT_INTERVAL)
        });
    }

    Ok(erasure_sets)
}

impl ErasureSets {
    // cleanup ".trash/" folder every 5m minutes with sufficient sleep cycles, between each
    // deletes a dynamic sleeper is used with a factor of 10 ratio with max delay between
    // deletes to be 2 seconds.
    pub async fn cleanup_deleted_objects(&self, ctx: &Ctx) {
        let mut timer = Box::pin(tokio::time::sleep(self.deps.cfg.api_config.get_delete_cleanup_interval()));

        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = &mut timer => {
                    let mut futs = vec![];
                    for set in &self.sets {
                        let set = set.clone();
                        let ctx = ctx.clone();
                        futs.push(async move {
                            set.cleanup_deleted_objects(&ctx).await;
                        });
                    }
                    futures::future::join_all(futs).await;

                    // Reset for the next interval
                    timer = Box::pin(tokio::time::sleep(self.deps.cfg.api_config.get_delete_cleanup_interval()));
                }
            }
        }
    }

    pub async fn cleanup_stale_uploads(&self, ctx: &Ctx) {
        let mut timer = Box::pin(tokio::time::sleep(self.deps.cfg.api_config.get_stale_uploads_cleanup_interval()));
        let changed = self.deps.infra.stale_uploads_cleanup_interval_changed_ch.1.clone();

        loop {
            let mut receiver = changed.lock().await;
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = &mut timer => {
                    drop(receiver);
                    let mut futs = vec![];
                    for set in &self.sets {
                        let set = set.clone();
                        let _ctx = ctx.clone();
                        futs.push(async move {
                            set.cleanup_stale_uploads().await;
                        });
                    }
                    futures::future::join_all(futs).await;
                }
                _ = receiver.recv() => {}
            }

            // Reset for the next interval
            timer = Box::pin(tokio::time::sleep(self.deps.cfg.api_config.get_stale_uploads_cleanup_interval()));
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "auditObjectOp")]
pub struct AuditObjectOp {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "poolId")]
    pub pool: i32,
    #[serde(rename = "setId")]
    pub set: i32,
}

impl AuditObjectOp {
    pub fn string(&self) -> String {
        let op = self;
        // Flatten the auditObjectOp
        format!("name={},pool={},set={}", op.name, op.pool, op.set)
    }
}

// Add erasure set information to the current context
pub fn audit_object_erasure_set(ctx: &Ctx, api: &str, object: &str, set: &ErasureObjects) {
    if logger::audit_targets().is_empty() {
        return;
    }

    let op = AuditObjectOp {
        name: decode_dir_object(object),
        pool: set.pool_index as i32 + 1,
        set: set.set_index as i32 + 1,
    };

    logger::get_req_info(ctx).append_tags(api, &op.string());
}

impl ErasureSets {
    // NewNSLock - initialize a new namespace RWLocker instance.
    pub fn new_ns_lock(&self, bucket: &str, objects: impl s3lite_types::reloc::locking::NsObjects) -> Arc<dyn RWLocker> {
        self.sets[0].new_ns_lock(bucket, objects)
    }

    // SetDriveCount returns the current drives per set.
    pub fn set_drive_count(&self) -> usize {
        self.set_drive_count
    }

    // StorageInfo - combines output of StorageInfo across all erasure coded object sets.
    pub async fn storage_info(&self, ctx: &Ctx) -> StorageInfo {
        let mut storage_info = admin_types::StorageInfo::default();

        let futs = self.sets.iter().map(|set| async move { set.storage_info(ctx).await });
        let storage_infos: Vec<StorageInfo> = futures::future::join_all(futs).await;

        for lstorage_info in &storage_infos {
            storage_info.disks.extend(lstorage_info.disks.iter().cloned());
        }

        storage_info
    }

    // StorageInfo - combines output of StorageInfo across all erasure coded object sets.
    pub async fn local_storage_info(&self, ctx: &Ctx, metrics: bool) -> StorageInfo {
        let mut storage_info = StorageInfo::default();

        let futs = self.sets.iter().map(|set| async move { set.local_storage_info(ctx, metrics).await });
        let storage_infos: Vec<StorageInfo> = futures::future::join_all(futs).await;

        for lstorage_info in &storage_infos {
            storage_info.disks.extend(lstorage_info.disks.iter().cloned());
        }

        storage_info
    }

    // Shutdown shutsdown all erasure coded sets in parallel
    // returns error upon first error.
    pub async fn shutdown(&self, ctx: &Ctx) -> Result<()> {
        let futs = self.sets.iter().map(|set| async move { set.shutdown(ctx).await });
        let errs: Vec<Result<()>> = futures::future::join_all(futs).await;

        for error in errs {
            error?;
        }
        Ok(())
    }
}

// hashes the key returning an integer based on the input algorithm.
// This function currently supports
// - CRCMOD
// - SIPMOD
// - all new algos.
pub fn sip_hash_mod(key: &str, cardinality: i32, id: [u8; 16]) -> i32 {
    if cardinality <= 0 {
        return -1;
    }
    // use the faster version as per siphash docs
    // https://github.com/dchest/siphash#usage
    let k0 = u64::from_le_bytes(id[0..8].try_into().unwrap());
    let k1 = u64::from_le_bytes(id[8..16].try_into().unwrap());
    let mut hasher = SipHasher24::new_with_keys(k0, k1);
    hasher.write(key.as_bytes());
    let sum64 = hasher.finish();
    (sum64 % (cardinality as u64)) as i32
}

pub fn crc_hash_mod(key: &str, cardinality: i32) -> i32 {
    if cardinality <= 0 {
        return -1;
    }
    let key_crc = crc32fast::hash(key.as_bytes()); // crc32.Checksum(.., crc32.IEEETable)
    (key_crc % (cardinality as u32)) as i32
}

pub fn hash_key(algo: &str, key: &str, cardinality: i32, id: [u8; 16]) -> i32 {
    if algo == FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1 {
        crc_hash_mod(key, cardinality)
    } else if algo == FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V2 || algo == FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3 {
        sip_hash_mod(key, cardinality, id)
    } else {
        // Unknown algorithm returns -1, also if cardinality is lesser than 0.
        -1
    }
}

impl ErasureSets {
    // Returns always a same erasure coded set for a given input.
    pub fn get_hashed_set_index(&self, input: &str) -> i32 {
        hash_key(&self.distribution_algo, input, self.sets.len() as i32, self.deployment_id)
    }

    // Returns always a same erasure coded set for a given input.
    pub fn get_hashed_set(&self, input: &str) -> Arc<ErasureObjects> {
        self.sets[self.get_hashed_set_index(input) as usize].clone()
    }
}
