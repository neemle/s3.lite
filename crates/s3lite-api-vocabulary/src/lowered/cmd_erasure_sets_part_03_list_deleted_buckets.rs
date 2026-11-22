//! Items lowered out of `cmd/erasure_sets/part_03_list_deleted_buckets` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use s3lite_service_core::cmd::BUCKET_METADATA_OP_IGNORED_ERRS;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_service_core::cmd::DELETED_BUCKETS_PREFIX;
use anyhow::Error;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_types::cmd::StorageError;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::VolInfo;
use s3lite_erasure::cmd::reduce_read_quorum_errs;
use s3lite_ctx::Ctx;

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
            if let Ok(mut vi) = disk.stat_vol(ctx, (path_join(&[sys_dirs.meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, vol_name])).to_string()).await {
                vi.name = vol_name.strip_suffix(SLASH_SEPARATOR).unwrap_or(vol_name).to_string();
                del_buckets.insert(vol_name.clone(), vi);
            }
        }
        None
    });
    let mut errs: Vec<Option<Error>> = futures::future::join_all(futs).await;
    match reduce_read_quorum_errs(ctx, &mut errs, &s3lite_errkit::as_matchers(&BUCKET_METADATA_OP_IGNORED_ERRS[..]), read_quorum as i64) {
        Some(err) => Err(err),
        None => Ok(()),
    }
}
