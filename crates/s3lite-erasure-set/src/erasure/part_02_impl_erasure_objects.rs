use std::sync::Arc;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::cmd::DiskInfo;
use s3lite_types::cmd::DiskInfoOptions;
use s3lite_service_core::cmd::DynamicSleeper;
use s3lite_types::cmd::Endpoint;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_sysio::fsmode::FileMode;
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_service_core::cmd::ObjectIO;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::readers::PutObjReader;
use s3lite_service_core::cmd::ReadRequest;
use s3lite_service_core::cmd::Result;
use s3lite_types::cmd::StorageError;
use s3lite_types::cmd::StorageInfo;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_xl_storage::host::XlStorageHost;
use anyhow::anyhow;
use s3lite_service_core::cmd::get_storage_info;
use s3lite_xl_storage::cmd::read_dir_fn;
use s3lite_xl_storage::cmd::remove_directory_tree;
use s3lite_service_core::cmd::scanner_log_if;
use s3lite_ctx::Ctx;
use s3lite_kernel::internal::ioutil as xioutil;
use tokio::sync::mpsc;
use super::namespace_scan::{NamespaceScan, ScanCycle};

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

// cleanupDeletedOnDisk removes what the trash of one local drive holds, one entry at a time under the drive's deadline.
async fn cleanup_deleted_on_disk(ctx: Ctx, xl: Arc<dyn XlStorageHost>, sleeper: Arc<DynamicSleeper>, disk: Arc<dyn StorageAPI>, sys_dirs: SysDirs) {
    let drive_path = disk.endpoint().path.clone();
    // readDirFn's filter is synchronous: collect the entries, then run the (async) deadline workers.
    let mut ddirs: Vec<String> = Vec::new();
    let _ = read_dir_fn(&*xl, &path_join(&[&drive_path, sys_dirs.trash()]), |ddir: String, _typ: FileMode| -> Result<()> {
        ddirs.push(ddir);
        Ok(())
    });
    for ddir in ddirs {
        let worker = xioutil::new_deadline_worker(xl.drive_max_timeout());
        let (ctx, drive_path, xl, sleeper, sys_dirs) = (ctx.clone(), drive_path.clone(), xl.clone(), sleeper.clone(), sys_dirs.clone());
        let _ = worker.run(move || -> Result<()> {
            let wait = sleeper.timer(&ctx);
            let _ = remove_directory_tree(&*xl, &path_join(&[&drive_path, sys_dirs.trash(), &ddir]));
            s3lite_rt::block_on(wait);
            Ok(())
        }).await;
    }
}

type DiskWithInfo = (Option<Arc<dyn StorageAPI>>, DiskInfo);

/// The usable disks of a set, grouped by how well they can take work: idle disks first, then scanning ones, then healing ones.
#[derive(Default)]
struct DiskTiers {
    idle: Vec<DiskWithInfo>,
    scanning: Vec<DiskWithInfo>,
    healing: Vec<DiskWithInfo>,
    healing_count: i32,
}

impl DiskTiers {
    fn add(&mut self, disk: &Option<Arc<dyn StorageAPI>>, info: DiskInfo, incl_healing: bool) {
        // Check if one of the drives in the set is being healed.
        // this information is used by scanner to skip healing
        // this erasure set while it calculates the usage.
        if !info.error.is_empty() {
            return;
        }
        let (is_healing, is_scanning) = (info.healing, info.scanning);
        let entry = (disk.clone(), info);
        if is_healing {
            self.healing_count += 1;
            if incl_healing {
                self.healing.push(entry);
            }
        } else if is_scanning {
            self.scanning.push(entry);
        } else {
            self.idle.push(entry);
        }
    }

    /// Prefers disks that are not being scanned, then adds the scanning and the healing ones.
    fn into_ordered(self) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<DiskInfo>, i32) {
        let (disks, infos) = self.idle.into_iter().chain(self.scanning).chain(self.healing).unzip();
        (disks, infos, self.healing_count)
    }
}
