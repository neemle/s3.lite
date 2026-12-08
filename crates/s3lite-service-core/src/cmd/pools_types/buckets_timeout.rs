use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use s3lite_urlkit as url;
use s3lite_kernel::domain::kernel::bucketname::is_reserved_or_invalid_bucket;
use crate::{admin_types, s3_client};
use crate::internal::{auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use crate::cmd::pools_types::constants::BUCKET_METADATA_OP_IGNORED_ERRS;
use crate::cmd::pools_types::replication_trust::ReplicationTrust;
use crate::cmd::pools_types::replica_trust::ReplicaTrust;
use crate::cmd::pools_types::drive_counters::DriveCounters;

pub fn is_trusted_replication(ctx: &Ctx) -> bool {
    let trusted: bool = ctx.value::<ReplicationTrust>().is_some_and(|trust| trust.0);
    trusted
}

pub fn is_replica_trusted(ctx: &Ctx) -> bool {
    let trusted: bool = ctx.value::<ReplicaTrust>().is_some_and(|trust| trust.0);
    trusted
}

// isAllBucketsNotFound will return true if all the errors are either StorageError::FileNotFound
// or StorageError::FileCorrupt
// A 0 length slice will always return false.
pub fn is_all_buckets_not_found(errs: &[Option<Error>]) -> bool {
    if errs.is_empty() {
        return false;
    }
    // (Both kinds are asked for every error: no branch tells them apart.)
    let not_found_count = errs.iter().flatten().filter(|err| [s3lite_errkit::has(err, &StorageError::VolumeNotFound), is_err_bucket_not_found(err)].contains(&true)).count();
    errs.len() == not_found_count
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

// listDeletedBuckets lists deleted buckets from all disks.
pub async fn list_deleted_buckets(ctx: &Ctx, storage_disks: &[Option<Arc<dyn StorageAPI>>], del_buckets: &dashmap::DashMap<String, VolInfo>, read_quorum: usize, sys_dirs: &SysDirs) -> Result<()> {
    // TODO(port): errgroup.WithNErrs + g.Go emulated with join_all
    let futs = (0..storage_disks.len()).map(|index| async move {
        let Some(disk) = &storage_disks[index] else {
            // we ignore disk not found errors
            return None;
        };
        let vols_info = match disk.list_dir(ctx, "".to_string(), StoragePath::new(sys_dirs.meta().to_string(), (path_join(&[BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX])).to_string()), -1).await {
            Ok(names) => names,
            Err(err) => {
                if s3lite_errkit::has(&err, &StorageError::FileNotFound) {
                    return None;
                }
                return Some(err);
            }
        };
        for vol_name in &vols_info {
            // (A volume that cannot be stat'ed is not listed as deleted.)
            let stat = disk.stat_vol(ctx, (path_join(&[sys_dirs.meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, vol_name])).to_string()).await;
            let _ = stat.map(|mut vi| {
                vi.name = vol_name.strip_suffix(SLASH_SEPARATOR).unwrap_or(vol_name).to_string();
                del_buckets.insert(vi.name.clone(), vi);
            });
        }
        None
    });
    let mut errs: Vec<Option<Error>> = futures::future::join_all(futs).await;
    match reduce_read_quorum_errs(ctx, &mut errs, &s3lite_errkit::as_matchers(&BUCKET_METADATA_OP_IGNORED_ERRS[..]), read_quorum as i64) {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

pub fn get_online_offline_disks_stats(disks_info: &[admin_types::Disk]) -> (admin_types::BackendDisks, admin_types::BackendDisks) {
    let mut counters = DriveCounters::new(disks_info);
    for disk in disks_info {
        counters.record(disk);
    }

    let root_disk_count = disks_info.iter().filter(|disk| disk.root_disk).count();

    // Count offline disks as well to ensure consistent
    // reportability of offline drives on local setups.
    if disks_info.len() != root_disk_count + counters.offline.sum() as usize {
        counters.reclassify_root_disks(disks_info);
    }
    (counters.online, counters.offline)
}

// isServerResolvable - checks if the endpoint is resolvable
// by sending a naked HTTP request with liveness checks.
pub async fn is_server_resolvable(infra: &InfraState, endpoint: &Endpoint, timeout: Duration) -> Result<()> {
    let server_url = url::URL {
        scheme: endpoint.scheme.clone(),
        host: endpoint.host.clone(),
        path: path_join(&[HEALTH_CHECK_PATH_PREFIX.get(), HEALTH_CHECK_LIVENESS_PATH]),
        ..Default::default()
    };

    let transport = crate::cmd::utils::transport_or_default(infra.internode_transport.read().clone());

    let ctx = GLOBAL_CONTEXT.with_timeout(timeout);

    // Indicate that the liveness check for a peer call
    let req = http::Request::get(server_url.string()).header(xhttp::SRV_PEER_CALL.get(), "true").body(Bytes::new())?;

    xhttp::round_trip_ctx(&*transport, &ctx, req).await?;

    ctx.cancel();
    Ok(())
}

/// The default of `globalDeleteOperationTimeout`.
pub fn new_delete_operation_timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(5 * 60), Duration::from_secs(60))
}

/// The default of `globalListingOperationTimeout`: its own failure history and a five-second caller budget.
pub fn new_listing_operation_timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(5), Duration::from_secs(5))
}

/// The default of `globalOperationTimeout`.
pub fn new_operation_timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout(Duration::from_secs(10 * 60), Duration::from_secs(5 * 60))
}

/// The default of `sharedLockTimeout`.
pub fn new_shared_lock_timeout() -> Arc<DynamicTimeout> {
    new_dynamic_timeout_with_opts(DynamicTimeoutOpts {
        timeout: Duration::from_secs(30),
        minimum: Duration::from_secs(10),
        retry_interval: Duration::from_secs(60),
    })
}

/// Counts the volumes of one disk into `heal_buckets`; returns the listing error of the disk.
async fn count_volumes_of_disk(ctx: &Ctx, disk: Option<&Arc<dyn StorageAPI>>, heal_buckets: &dashmap::DashMap<String, VolInfo>, sys_dirs: &SysDirs) -> Option<Error> {
    // (A disk that is not there has no volumes to count.)
    futures::future::OptionFuture::from(disk.map(|disk| count_volumes_listed_by(ctx, disk, heal_buckets, sys_dirs))).await.flatten()
}

async fn count_volumes_listed_by(ctx: &Ctx, disk: &Arc<dyn StorageAPI>, heal_buckets: &dashmap::DashMap<String, VolInfo>, sys_dirs: &SysDirs) -> Option<Error> {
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

pub fn with_replication_trust(ctx: &Ctx, trusted: bool, replica_trusted: bool) -> Ctx {
    let ctx = ctx.with_value(ReplicationTrust(trusted));
    ctx.with_value(ReplicaTrust(trusted && replica_trusted))
}

#[cfg(test)]
#[path = "volume_disk_tests.rs"]
mod volume_disk_tests;
