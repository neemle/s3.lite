use crate::prelude::*;
use crate::*;
use crate::ObjectLayerDeps;
use crate::prelude::Arc;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use crate::internal::dsync;
use tokio::sync::mpsc;
use crate::erasure::namespace_scan::{NamespaceScan, ScanCycle};
use crate::erasure::disk_info::{cleanup_deleted_on_disk, get_storage_info};
use crate::erasure::disk_tiers::DiskTiers;

// erasureObjects - Implements ER object layer.
#[derive(Clone)]
pub struct ErasureObjects {
    pub set_drive_count: usize,
    pub default_parity_count: usize,

    pub set_index: usize,
    pub pool_index: usize,

    // getDisks returns list of storageAPIs.
    pub get_disks: Arc<dyn Fn() -> Vec<Option<Arc<dyn StorageAPI>>> + Send + Sync>,

    // getLockers returns list of remote and local lockers.
    pub get_lockers: Arc<dyn Fn() -> (Vec<Arc<dyn dsync::NetLocker>>, String) + Send + Sync>,

    // getEndpoints returns list of endpoint belonging this set.
    // some may be local and some remote.
    pub get_endpoints: Arc<dyn Fn() -> Vec<Endpoint> + Send + Sync>,

    // getEndpoints returns list of endpoint strings belonging this set.
    // some may be local and some remote.
    pub get_endpoint_strings: Arc<dyn Fn() -> Vec<String> + Send + Sync>,

    // Locker mutex map.
    pub ns_mutex: Arc<NsLockMap>,

    // The shared handles of the object layer (local drive registry, lock timeouts, shard buffer pool).
    pub deps: Arc<ObjectLayerDeps>,
}

impl ErasureObjects {
/// The system directory of this deployment.
    pub fn sys(&self) -> &SysDirs {
        &self.deps.sys
    }

pub fn get_disks(&self) -> Vec<Option<Arc<dyn StorageAPI>>> {
        (self.get_disks)()
    }

pub fn get_endpoints(&self) -> Vec<Endpoint> {
        (self.get_endpoints)()
    }

// NewNSLock - initialize a new namespace RWLocker instance.
    pub fn new_ns_lock(&self, bucket: &str, objects: impl s3lite_types::reloc::locking::NsObjects) -> Arc<dyn RWLocker> {
        let er = self;
        let gl = er.get_lockers.clone();
        er.ns_mutex.new_ns_lock(
            Arc::new(move || {
                let (lockers, owner) = gl();
                (lockers.into_iter().map(Some).collect(), owner)
            }),
            bucket,
            objects,
        )
    }

// Shutdown function for object storage interface.
    pub async fn shutdown(&self, _ctx: &Ctx) -> Result<()> {
        let er = self;
        // Add any object layer shutdown activities here.
        close_storage_disks(&(er.get_disks)());
        Ok(())
    }

// defaultWQuorum write quorum based on setDriveCount and defaultParityCount
    pub fn default_w_quorum(&self) -> usize {
        let er = self;
        let data_count = er.set_drive_count - er.default_parity_count;
        if data_count == er.default_parity_count {
            return data_count + 1;
        }
        data_count
    }

// defaultRQuorum read quorum based on setDriveCount and defaultParityCount
    pub fn default_r_quorum(&self) -> usize {
        let er = self;
        er.set_drive_count - er.default_parity_count
    }
}

impl ErasureObjects {
// StorageInfo - returns underlying storage statistics.
    pub async fn storage_info(&self, _ctx: &Ctx) -> StorageInfo {
        let er = self;
        let disks = (er.get_disks)();
        let endpoints = (er.get_endpoints)();
        get_storage_info(&disks, &endpoints, true).await
    }

// LocalStorageInfo - returns underlying local storage statistics.
    pub async fn local_storage_info(&self, _ctx: &Ctx, metrics: bool) -> StorageInfo {
        let er = self;
        let disks = (er.get_disks)();
        let endpoints = (er.get_endpoints)();

        let (local_disks, local_endpoints): (Vec<Option<Arc<dyn StorageAPI>>>, Vec<Endpoint>) = disks.into_iter().zip(endpoints).filter(|(_, endpoint)| endpoint.is_local).unzip();

        get_storage_info(&local_disks, &local_endpoints, metrics).await
    }

// getOnlineDisksWithHealingAndInfo - returns online disks and overall healing status.
    // Disks are ordered in the following groups:
    // - Non-scanning disks
    // - Non-healing disks
    // - Healing disks (if inclHealing is true)
    pub async fn get_online_disks_with_healing_and_info(&self, incl_healing: bool) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<DiskInfo>, i32) {
        let disks = (self.get_disks)();
        let infos = Self::probe_disk_infos(&disks).await;
        let mut tiers = DiskTiers::default();
        for (disk, info) in disks.iter().zip(infos) {
            tiers.add(disk, info, incl_healing);
        }
        tiers.into_ordered()
    }

async fn probe_disk_infos(disks: &[Option<Arc<dyn StorageAPI>>]) -> Vec<DiskInfo> {
        futures::future::join_all(disks.iter().cloned().map(Self::probe_disk)).await
    }

/// The info of one disk; a disk that is missing or unreachable (unformatted or not accessible) carries the reason in `error`.
    async fn probe_disk(disk: Option<Arc<dyn StorageAPI>>) -> DiskInfo {
        let Some(disk) = disk else {
            return DiskInfo { error: StorageError::DiskNotFound.to_string(), ..Default::default() };
        };
        disk.disk_info(&Ctx::background(), DiskInfoOptions::default()).await.unwrap_or_else(|err| DiskInfo { error: err.to_string(), ..Default::default() })
    }

pub async fn get_online_disks_with_healing(&self, incl_healing: bool) -> (Vec<Option<Arc<dyn StorageAPI>>>, bool) {
        let er = self;
        let (new_disks, _, healing) = er.get_online_disks_with_healing_and_info(incl_healing).await;
        (new_disks, healing > 0)
    }

// Clean-up previously deleted objects. from .minio.sys/tmp/.trash/
    pub async fn cleanup_deleted_objects(&self, ctx: &Ctx) {
        let mut handles = vec![];
        for disk in self.get_local_disks() {
            handles.push(tokio::spawn(cleanup_deleted_on_disk(ctx.clone(), self.deps.xl.clone(), self.deps.scanner.delete_cleanup_sleeper.clone(), disk, self.sys().clone())));
        }
        for handle in handles {
            let _ = handle.await;
        }
    }

// nsScanner will start scanning buckets and send updated totals as they are traversed.
    // Updates are sent on a regular basis and the caller *must* consume them.
    pub async fn ns_scanner(&self, ctx: &Ctx, buckets: Vec<BucketInfo>, updates: mpsc::Sender<DataUsageCache>, cycle: ScanCycle) -> Result<()> {
        if buckets.is_empty() {
            return Ok(());
        }

        // Collect disks we can use.
        let (disks, healing) = self.get_online_disks_with_healing(false).await;
        if disks.is_empty() {
            scanner_log_if(ctx, &anyhow!("data-scanner: all drives are offline or being healed, skipping scanner cycle"), &[]);
            return Ok(());
        }

        NamespaceScan::new(self.clone(), ctx.clone(), cycle, healing).run(buckets, disks, updates).await
    }
}

// Go: *erasureObjects is passed as an objectIO (GetObjectNInfo/PutObject), e.g. to load and save the data usage cache.
#[async_trait::async_trait]
impl ObjectIO for ErasureObjects {
    fn store_sys_dirs(&self) -> &SysDirs {
        self.sys()
    }
    async fn get_object_n_info(&self, _ctx: &tokio_util::sync::CancellationToken, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        ErasureObjects::get_object_n_info(self, object, request.rs.as_ref(), &request.headers, options).await
    }
    async fn put_object(&self, _ctx: &tokio_util::sync::CancellationToken, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        ErasureObjects::put_object(self, object.bucket, object.object, data, options).await
    }
}
