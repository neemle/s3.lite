//! Items lowered out of `cmd/erasure_healing/part_01_healing_metric` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use crate::cmd::BUCKET_METADATA_OP_IGNORED_ERRS;
use crate::cmd::Error;
use s3lite_metacache::cmd::MetaCacheEntry;
use crate::cmd::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::VolInfo;
use crate::cmd::is_reserved_or_invalid_bucket;
use s3lite_erasure::cmd::reduce_read_quorum_errs;
use s3lite_admin_types;
use s3lite_ctx::Ctx;
use crate::internal::logger;
pub use s3lite_types::reloc::erasure::{X_SRV_DATA_MOV, X_SRV_HEALING};

/// The per-entry heal callback of `listAndHeal`: Go's `healEntry func(bucket string, entry metaCacheEntry, scanMode) error`,
/// asynchronous because healing an entry does storage I/O (the lister awaits it, nothing blocks a worker thread).
pub type HealEntryFn = Arc<dyn Fn(String, MetaCacheEntry, admin_types::HealScanMode) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;

/// What `list_and_heal` lists and how deep it heals.
pub struct HealListing<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub recursive: bool,
    pub scan_mode: admin_types::HealScanMode,
}

// listAllBuckets lists all buckets from all disks. It also
// returns the occurrence of each buckets in all disks
pub async fn list_all_buckets(ctx: &Ctx, storage_disks: &[Option<Arc<dyn StorageAPI>>], heal_buckets: &dashmap::DashMap<String, VolInfo>, read_quorum: i64, sys_dirs: &SysDirs) -> Result<()> {
    // TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
    let listings = storage_disks.iter().map(|disk| count_volumes_of_disk(ctx, disk.as_ref(), heal_buckets, sys_dirs));
    let mut gerrs: Vec<Option<Error>> = futures::future::join_all(listings).await;
    if let Some(err) = reduce_read_quorum_errs(ctx, &mut gerrs, &s3lite_errkit::as_matchers(&BUCKET_METADATA_OP_IGNORED_ERRS[..]), read_quorum) {
        return Err(err);
    }

    heal_buckets.retain(|_, vol_info| (vol_info.count as i64) >= read_quorum);

    Ok(())
}

/// Counts the volumes of one disk into `heal_buckets`; returns the listing error of the disk.
pub async fn count_volumes_of_disk(ctx: &Ctx, disk: Option<&Arc<dyn StorageAPI>>, heal_buckets: &dashmap::DashMap<String, VolInfo>, sys_dirs: &SysDirs) -> Option<Error> {
    let disk = disk?;
    let vols_info = match disk.list_vols(ctx).await {
        Ok(vols_info) => vols_info,
        Err(err) => return Some(err),
    };

    // StorageAPI can send volume names which are incompatible with buckets - these are skipped, like the meta-bucket.
    for vol_info in vols_info.iter().filter(|vol_info| !is_reserved_or_invalid_bucket(&vol_info.name, false, sys_dirs)) {
        heal_buckets
            .entry(vol_info.name.clone())
            .and_modify(|known| known.count += 1)
            .or_insert_with(|| VolInfo { name: vol_info.name.clone(), created: vol_info.created.clone(), count: 1, ..Default::default() });
    }
    None
}
