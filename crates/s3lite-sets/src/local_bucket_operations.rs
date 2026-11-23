use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use crate::cmd::BUCKET_OP_IGNORED_ERRS;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::cmd::BucketOptions;
use s3lite_kernel::domain::kernel::objnames::DELETED_BUCKETS_PREFIX;
use s3lite_ports::cmd::DeleteBucketOptions;
use anyhow::Error;
use s3lite_ports::cmd::LocalDrives;
use s3lite_ports::cmd::MakeBucketOptions;
use anyhow::Result;
use s3lite_types::cmd::StorageError;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::cmd::VolInfo;
use crate::cmd::is_all_buckets_not_found;
use crate::cmd::list_all_buckets;
use crate::cmd::list_deleted_buckets;
use s3lite_erasure::cmd::reduce_read_quorum_errs;
use s3lite_erasure::cmd::reduce_write_quorum_errs;
use s3lite_admin_types as admin_types;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use anyhow::anyhow;
use s3lite_kernel::fan_out::fan_out_to;
use s3lite_ports::cmd::local_drives;
use s3lite_service_core::cmd::{Type, buckets};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;

pub async fn list_buckets_local(drives: &LocalDrives, ctx: &Ctx, options: BucketOptions, sys_dirs: &SysDirs) -> Result<Vec<BucketInfo>> {
    let local_drives = drives.snapshot();

    let quorum = local_drives.len() / 2;

    let mut buckets: Vec<BucketInfo> = Vec::with_capacity(32);
    let heal_buckets = dashmap::DashMap::<String, VolInfo>::new();

    // lists all unique buckets across drives.
    list_all_buckets(ctx, &local_drives, &heal_buckets, quorum as i64, sys_dirs).await?;

    // include deleted buckets in listBuckets output
    let deleted_buckets = dashmap::DashMap::<String, VolInfo>::new();

    if options.deleted {
        // lists all deleted buckets across drives.
        list_deleted_buckets(ctx, &local_drives, &deleted_buckets, quorum, sys_dirs).await?;
    }

    for entry in heal_buckets.iter() {
        let vol_info = entry.value();
        let mut bucket_info = BucketInfo { name: vol_info.name.clone(), created: vol_info.created, ..Default::default() };
        if let Some(deleted_info) = deleted_buckets.get(&vol_info.name) {
            bucket_info.deleted = deleted_info.created;
        }
        buckets.push(bucket_info);
    }

    for entry in deleted_buckets.iter() {
        let deleted_info = entry.value();
        if !heal_buckets.contains_key(&deleted_info.name) {
            buckets.push(BucketInfo { name: deleted_info.name.clone(), deleted: deleted_info.created, ..Default::default() });
        }
    }

    Ok(buckets)
}

/// The state a drive reports for a bucket heal, from what looking the bucket up on it returned.
pub fn bucket_drive_state(lookup_error: Option<&Error>) -> &'static str {
    match lookup_error {
        None => admin_types::DRIVE_STATE_OK,
        Some(error) if s3lite_errkit::has(error, &StorageError::DiskNotFound) => admin_types::DRIVE_STATE_OFFLINE,
        Some(error) if !s3lite_errkit::has(error, &StorageError::VolumeNotFound) => admin_types::DRIVE_STATE_CORRUPT,
        Some(_) => admin_types::DRIVE_STATE_MISSING,
    }
}

pub fn heal_drive_infos(local_drives: &[Option<Arc<dyn StorageAPI>>], states: &[&str]) -> Vec<admin_types::HealDriveInfo> {
    local_drives
        .iter()
        .zip(states)
        .map(|(local_drive, state)| admin_types::HealDriveInfo {
            uuid: String::new(),
            endpoint: local_drive.as_ref().unwrap().endpoint().string(),
            state: (*state).to_string(),
        })
        .collect()
}

/// Makes the bucket on the drives that miss it; returns the state of every drive afterwards.
pub async fn recreate_missing_bucket<'a>(local_drives: &[Option<Arc<dyn StorageAPI>>], ctx: &Ctx, bucket: &str, before_state: &[&'a str]) -> Vec<&'a str> {
    let missing_drives: Vec<Option<Arc<dyn StorageAPI>>> = local_drives.iter().zip(before_state).map(|(local_drive, state)| local_drive.clone().filter(|_| *state == admin_types::DRIVE_STATE_MISSING)).collect();
    let (_, make_errs) = fan_out_to(&missing_drives, disk_not_found, 0, |local_drive| {
        let (ctx, bucket) = (ctx.clone(), bucket.to_string());
        async move { local_drive.make_vol(&ctx, bucket).await }
    }).await;
    let mut after_state = before_state.to_vec();
    for (index, make_error) in make_errs.iter().enumerate() {
        if missing_drives[index].is_some() && make_error.is_none() {
            after_state[index] = admin_types::DRIVE_STATE_OK;
        }
    }
    after_state
}

/// Looks the bucket up on every drive: the state each drive reports for it, and the errors of the lookups.
pub async fn look_up_bucket(local_drives: &[Option<Arc<dyn StorageAPI>>], ctx: &Ctx, bucket: &str) -> (Vec<&'static str>, Vec<Option<Error>>) {
    let (_, lookup_errs) = fan_out_to(local_drives, disk_not_found, 0, |local_drive| {
        let (ctx, bucket) = (ctx.clone(), bucket.to_string());
        async move {
            if bucket == SYS_RESERVED_BUCKET {
                return Ok(());
            }
            local_drive.stat_vol(&ctx, bucket).await.map(drop)
        }
    }).await;
    let states = lookup_errs.iter().map(|lookup_error| bucket_drive_state(lookup_error.as_ref())).collect();
    (states, lookup_errs)
}

/// Deletes the bucket on every drive, ignoring what the drives answer.
pub async fn delete_bucket_on_drives(local_drives: &[Option<Arc<dyn StorageAPI>>], ctx: &Ctx, bucket: &str) {
    fan_out_to(local_drives, disk_not_found, 0, |local_drive| {
        let (ctx, bucket) = (ctx.clone(), bucket.to_string());
        async move {
            let _ = local_drive.delete_vol(&ctx, bucket, false).await;
            Ok(())
        }
    }).await;
}

pub async fn heal_bucket_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts, sys_dirs: &SysDirs) -> Result<admin_types::HealResultItem> {
    let local_drives = drives.snapshot();
    let (before_state, lookup_errs) = look_up_bucket(&local_drives, ctx, bucket).await;

    // Initialize heal result info
    let mut res = admin_types::HealResultItem {
        type_: admin_types::HEAL_ITEM_BUCKET,
        bucket: bucket.to_string(),
        disk_count: local_drives.len(),
        set_count: -1, // explicitly set an invalid value -1, for bucket heal scenario
        ..Default::default()
    };

    // mutate only if not a dry-run
    if options.dry_run {
        return Ok(res);
    }
    res.before.drives = heal_drive_infos(&local_drives, &before_state);

    // check dangling and delete bucket only if its not a meta bucket
    if !sys_dirs.is_meta_bucket(bucket) && !is_all_buckets_not_found(&lookup_errs) && options.remove {
        delete_bucket_on_drives(&local_drives, ctx, bucket).await;
    }

    // Create the lost volume only if its not marked for delete
    let after_state = if options.remove { before_state.clone() } else { recreate_missing_bucket(&local_drives, ctx, bucket, &before_state).await };
    res.after.drives = heal_drive_infos(&local_drives, &after_state);
    Ok(res)
}

/// Stats the bucket on one drive; with `options.deleted` a bucket that is gone is looked up among the deleted ones.
pub async fn stat_bucket_on_drive(local_drive: &Arc<dyn StorageAPI>, ctx: &Ctx, bucket: &str, options: &BucketOptions, sys_dirs: &SysDirs) -> Result<BucketInfo> {
    let lookup_error = match local_drive.stat_vol(ctx, bucket.to_string()).await {
        Ok(vol_info) => return Ok(BucketInfo { name: bucket.to_string(), created: vol_info.created, ..Default::default() }),
        Err(lookup_error) => lookup_error,
    };
    if !options.deleted {
        return Err(lookup_error);
    }
    let deleted_path = path_join(&[sys_dirs.meta(), BUCKET_META_PREFIX, DELETED_BUCKETS_PREFIX, bucket]);
    match local_drive.stat_vol(ctx, deleted_path).await {
        Ok(vol_info) => Ok(BucketInfo { name: bucket.to_string(), deleted: vol_info.created, ..Default::default() }),
        Err(_) => Err(lookup_error),
    }
}

pub async fn get_bucket_info_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: BucketOptions, sys_dirs: &SysDirs) -> Result<BucketInfo> {
    let local_drives = drives.snapshot();

    // Stat the bucket on all underlying storage disks.
    let (buckets_info, mut errs) = fan_out_to(&local_drives, disk_not_found, 32, |local_drive| {
        let (ctx, bucket, options, sys_dirs) = (ctx.clone(), bucket.to_string(), options.clone(), sys_dirs.clone());
        async move { stat_bucket_on_drive(&local_drive, &ctx, &bucket, &options, &sys_dirs).await }
    }).await;
    if let Some(error) = reduce_read_quorum_errs(ctx, &mut errs, &bucket_op_ignored_errs(), (local_drives.len() / 2) as i64) {
        return Err(error);
    }

    Ok(errs.iter().position(Option::is_none).map(|index| buckets_info[index].clone()).unwrap_or_default())
}

pub async fn make_bucket_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
    let local_drives = drives.snapshot();

    // Make a volume entry on all underlying storage disks.
    let (_, mut errs) = fan_out_to(&local_drives, disk_not_found, 32, |local_drive| {
        let (ctx, bucket, options) = (ctx.clone(), bucket.to_string(), options.clone());
        async move {
            match local_drive.make_vol(&ctx, bucket).await {
                // No need to return error when force create was requested.
                Err(error) if options.force_create && s3lite_errkit::has(&error, &StorageError::VolumeExists) => Ok(()),
                result => result,
            }
        }
    }).await;
    reduce_write_quorum_errs(ctx, &mut errs, &bucket_op_ignored_errs(), ((local_drives.len() / 2) + 1) as i64).map_or(Ok(()), Err)
}

pub async fn delete_bucket_local(drives: &LocalDrives, ctx: &Ctx, bucket: &str, options: DeleteBucketOptions) -> Result<()> {
    let local_drives = drives.snapshot();

    let (_, mut errs) = fan_out_to(&local_drives, disk_not_found, 32, |local_drive| {
        let (ctx, bucket, force) = (ctx.clone(), bucket.to_string(), options.force);
        async move { local_drive.delete_vol(&ctx, bucket, force).await }
    }).await;
    reduce_write_quorum_errs(ctx, &mut errs, &bucket_op_ignored_errs(), ((local_drives.len() / 2) + 1) as i64).map_or(Ok(()), Err)
}

/// The errors a bucket operation tolerates when it reduces the errors of its drives or peers.
pub fn bucket_op_ignored_errs() -> Vec<&'static dyn s3lite_errkit::ErrMatch> {
    BUCKET_OP_IGNORED_ERRS.iter().map(|error| error as &dyn s3lite_errkit::ErrMatch).collect()
}

pub fn disk_not_found() -> Error {
    StorageError::DiskNotFound.into()
}
