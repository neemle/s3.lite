use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_erasure::env::EngineHost;
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::{SetHash, SetPlacement};
use s3lite_rt::supervisor::spawn_supervised;
use siphasher::sip::SipHasher24;
use std::hash::Hasher;
use crate::erasure_sets::erasure_sets::ErasureSets;
use crate::erasure_sets::constants::DEFAULT_MONITOR_CONNECT_ENDPOINT_INTERVAL;
use crate::erasure_sets::erasure_sets_init::ErasureSetsInit;

// Initializes a new StorageAPI from the endpoint argument, returns
// StorageAPI and also `format` which exists on the disk.
pub async fn connect_endpoint(endpoint: Endpoint, host: &dyn EngineHost) -> Result<(Arc<dyn StorageAPI>, FormatErasureV3)> {
    let disk = host.new_storage_api(endpoint.clone(), StorageOpts {
        clean_up: false,
        health_check: false,
        ..Default::default()
    })?;

    let format = match load_format_erasure(&disk, false, &host.sys_dirs()).await {
        Ok(f) => f,
        Err(error) => {
            let _ = disk.close();
            // make sure to '%w' to wrap the error: anyhow context keeps `err` in the chain so that
            // errors::Is(err, StorageError::UnformattedDisk) (heal trigger in connectDisks) still matches.
            let message = format!("Drive: {} returned {}", disk.string(), error);
            return Err(error.context(message));
        }
    };

    let _ = disk.close();
    let disk = host.new_storage_api(endpoint, StorageOpts {
        clean_up: true,
        health_check: true,
        ..Default::default()
    })?;

    Ok((disk, format))
}

// The i,j'th position of the drive `disk_id` in the reference format:
//   - i'th position is the set index
//   - j'th position is the disk index in the current set
fn position_of_disk(ref_format: &FormatErasureV3, disk_id: &str) -> Option<(i32, i32)> {
    ref_format.erasure.sets.iter().enumerate().find_map(|(set_index, set)| {
        set.iter().position(|id| id == disk_id).map(|disk_index| (set_index as i32, disk_index as i32))
    })
}

// findDiskIndex - returns the i,j'th position of the input `diskID` against the reference
// format, after successful validation.
pub fn find_disk_index_by_disk_id(ref_format: &FormatErasureV3, disk_id: &str) -> Result<(i32, i32)> {
    if disk_id.is_empty() {
        return Err(StorageError::DiskNotFound.into());
    }
    if disk_id == OFFLINE_DISK_UUID {
        return Err(anyhow!("DriveID: {disk_id} is offline"));
    }
    position_of_disk(ref_format, disk_id).ok_or_else(|| anyhow!("DriveID: {disk_id} not found"))
}

// findDiskIndex - returns the i,j'th position of the input `format` against the reference
// format, after successful validation.
pub fn find_disk_index(ref_format: &FormatErasureV3, format: &FormatErasureV3) -> Result<(i32, i32)> {
    format_erasure_v3_check(ref_format, format)?;

    let disk_id = &format.erasure.this;
    if *disk_id == OFFLINE_DISK_UUID {
        return Err(anyhow!("DriveID: {disk_id} is offline"));
    }
    // The check above matches the layouts and verifies that the drive ID is in the layout.
    position_of_disk(ref_format, disk_id).ok_or(StorageError::DiskNotFound).map_err(Error::new)
}

// Whether the drive has an id, that is a format: an unformatted drive is not an error.
pub(super) fn is_formatted(ctx: &Ctx, disk: &dyn StorageAPI) -> bool {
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
pub async fn new_erasure_sets(ctx: &Ctx, init: ErasureSetsInit, deps: Arc<ObjectLayerDeps>) -> Arc<ErasureSets> {
    let erasure_sets = init.into_erasure_sets(ctx, &deps);

    // start cleanup stale uploads task.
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
    if !deps.node.is_testing() {
        let monitor = (erasure_sets.clone(), ctx.clone());
        spawn_supervised("monitor and connect endpoints", ctx.to_token(), move || {
            let (erasure_sets, ctx) = monitor.clone();
            erasure_sets.monitor_and_connect_endpoints(ctx, DEFAULT_MONITOR_CONNECT_ENDPOINT_INTERVAL)
        });
    }

    erasure_sets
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

/// [`hash_key`] asked of a disk format crate: the same set, and the same -1 for an unknown algorithm or a pool without sets.
pub fn set_index(format: &dyn ShardFormat, algo: &str, key: &str, cardinality: i32, id: [u8; 16]) -> i32 {
    let hash = match algo {
        FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1 => SetHash::Crc32,
        FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V2 | FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3 => SetHash::SipHash,
        _ => return -1,
    };
    let placement = SetPlacement {
        hash,
        deployment: id,
        sets: usize::try_from(cardinality).unwrap_or(0),
    };
    format.set_of(key.as_bytes(), &placement).map_or(-1, |set| set as i32)
}

// Whether a copy within one set that only changes the metadata is done in place, and whether it only adds a
// reference to the content of the version (CopyObject optimization where we don't create an entire copy
// of the content). The caller checks that the source is non-legacy before applying this policy.
pub(super) fn in_place_copy(src_opts: &ObjectOptions, dst_opts: &ObjectOptions) -> Option<bool> {
    // Version ID is set for the destination and source == destination version ID: perform an in-place update.
    if !dst_opts.version_id.is_empty() && src_opts.version_id == dst_opts.version_id {
        return Some(false);
    }
    // Destination is not versioned and source version ID is empty: perform an in-place update.
    if !dst_opts.versioned && src_opts.version_id.is_empty() {
        return Some(false);
    }
    (dst_opts.versioned && src_opts.version_id != dst_opts.version_id).then_some(true)
}

// The options of the put that copies the content of an object to its destination.
pub(super) fn copy_put_options(src_info: &ObjectInfo, dst_opts: &ObjectOptions) -> ObjectOptions {
    ObjectOptions {
        server_side_encryption: dst_opts.server_side_encryption.clone(),
        user_defined: src_info.user_defined.clone(),
        versioned: dst_opts.versioned,
        version_suspended: dst_opts.version_suspended,
        version_id: dst_opts.version_id.clone(),
        m_time: dst_opts.m_time,
        no_lock: dst_opts.no_lock,
        encrypt_fn: dst_opts.encrypt_fn.clone(),
        want_checksum: dst_opts.want_checksum.clone(),
        want_server_side_checksum_type: dst_opts.want_server_side_checksum_type,
        preserve_e_tag: dst_opts.preserve_e_tag.clone(),
        replication_request: dst_opts.replication_request,
        replica_lock_reconcile: dst_opts.replica_lock_reconcile,
        data_movement: dst_opts.data_movement,
        replica_object_info: dst_opts.replica_object_info.clone(),
        replica_content_guard: dst_opts.replica_content_guard.clone(),
        ..Default::default()
    }
}

// PutObjReader is shared (Arc) in ObjectInfo; putObject needs exclusive access.
pub(super) fn exclusive_reader(put_obj_reader: &mut Arc<PutObjReader>) -> &mut PutObjReader {
    if Arc::get_mut(put_obj_reader).is_none() {
        // TODO(compile): shared reader; sealMD5Fn (a non-Clone Box) cannot be carried over to the private copy
        *put_obj_reader = Arc::new(PutObjReader { reader: put_obj_reader.reader.clone(), raw_reader: put_obj_reader.raw_reader.clone(), checksum_reader: put_obj_reader.checksum_reader.clone(), seal_md5_fn: None });
    }
    Arc::get_mut(put_obj_reader).unwrap()
}

#[cfg(test)]
mod copy_policy_tests;
