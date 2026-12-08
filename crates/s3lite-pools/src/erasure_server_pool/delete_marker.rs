use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::pools_builder::PoolsBuilder;
use crate::erasure_server_pool::pool_errs::PoolErrs;

// Initialize new pool of erasure sets (the administration is installed and the pools are started by `new_erasure_server_pools` of the pool administration crate).
pub async fn assemble_server_pools(ctx: &Ctx, endpoint_server_pools: EndpointServerPools, deps: Arc<ObjectLayerDeps>) -> Result<Arc<ErasureServerPools>> {
    assemble_with_default_parity(ctx, endpoint_server_pools, deps, ec_drives_no_config).await
}

// The same, with the parity of a pool that no storage class names taken from `default_parity` (the storage class configuration).
pub(super) async fn assemble_with_default_parity(ctx: &Ctx, endpoint_server_pools: EndpointServerPools, deps: Arc<ObjectLayerDeps>, default_parity: fn(usize) -> Result<usize>) -> Result<Arc<ErasureServerPools>> {
    let s3_peer = Arc::new(new_s3_peer_sys(&endpoint_server_pools, &deps));
    let mut builder = PoolsBuilder {
        ctx,
        endpoint_server_pools: &endpoint_server_pools,
        deps: &deps,
        deployment_id: String::new(),
        common_parity_drives: 0,
        default_parity,
        deployment_id_bytes: [0u8; 16],
        server_pools: Vec::with_capacity(endpoint_server_pools.len()),
        local_drives: Vec::new(),
    };
    for (index, endpoints) in endpoint_server_pools.iter().enumerate() {
        builder.add_pool(index, endpoints).await?;
    }
    let PoolsBuilder { deployment_id_bytes, server_pools, local_drives, .. } = builder;

    if !deps.node.is_dist_erasure() {
        let drives: HashMap<String, Arc<dyn StorageAPI>> = local_drives.iter().map(|drive| (drive.endpoint().string(), drive.clone())).collect();
        deps.drives.replace_map(drives); // globalLocalDrivesMap
    }

    Ok(ErasureServerPools::assemble(server_pools, deployment_id_bytes, s3_peer, deps.clone()))
}

// The error of a read that found a delete marker as the latest version, which carries the marker as well.
pub(super) fn delete_marker_read_error(object: ObjectRef<'_>, requested_version_id: &str, marker: ObjectInfo) -> Error {
    let reason = if requested_version_id.is_empty() {
        // The reference returns (&GetObjectReader{ObjInfo: objInfo}, err): the info rides on the
        // error
        to_object_err(anyhow::Error::new(StorageError::FileNotFound), &[object.bucket, object.object])
    } else {
        // Make sure to return object info to provide extra information.
        to_object_err(anyhow::Error::new(RequestError::MethodNotAllowed), &[object.bucket, object.object])
    };
    with_object_info(marker, reason)
}

// A read that holds the lock of the object releases it at once on a failure and for an inlined object; otherwise the
// reader releases it when it is done.
pub(super) fn hand_over_read_lock(unlock: Option<Box<dyn FnOnce() + Send>>, read: Result<GetObjectReader>) -> Result<GetObjectReader> {
    match (read, unlock) {
        (Ok(mut reader), Some(unlock)) => {
            if reader.obj_info.inlined {
                unlock();
            } else {
                reader.with_cleanup_funcs(vec![unlock]);
            }
            Ok(reader)
        }
        (Err(err), Some(unlock)) => {
            unlock();
            Err(err)
        }
        (read, None) => read,
    }
}

// deleteQuorumMissing reports whether the set of object in pool has fewer
// online drives than a delete needs (N/2+1, as in erasureObjects.DeleteObjects).
pub fn delete_quorum_missing(pool: &ErasureSets, object: &str) -> bool {
    let disks = pool.get_hashed_set(object).get_disks();
    count_online_disks(&disks) < disks.len() / 2 + 1
}

// poolReadable reports whether pools lists pool idx with a readable version.
pub fn pool_readable(pools: &[PoolErrs], idx: usize) -> bool {
    pools.iter().find(|pool_err| pool_err.index == idx).is_some_and(|pool_err| pool_err.err.is_none())
}

// deletesData reports whether deleting obj removes an object or a version, as
// opposed to adding a delete marker (see erasureObjects.DeleteObjects).
pub fn deletes_data(object: &ObjectToDelete, options: &ObjectOptions) -> bool {
    if !object.version_id.is_empty() {
        return true;
    }
    let mut versioned = options.versioned;
    if let Some(prefix_enabled) = &options.prefix_enabled_fn {
        versioned = prefix_enabled(&object.object_name);
    }
    !versioned && !options.version_suspended
}

// The options of the write that copies the data of an object into a new object.
pub(super) fn rewrite_put_options(src_info: &ObjectInfo, dst_opts: &ObjectOptions) -> ObjectOptions {
    ObjectOptions {
        server_side_encryption: dst_opts.server_side_encryption.clone(),
        user_defined: src_info.user_defined.clone(),
        versioned: dst_opts.versioned,
        version_suspended: dst_opts.version_suspended,
        version_id: dst_opts.version_id.clone(),
        m_time: dst_opts.m_time,
        no_lock: true,
        encrypt_fn: dst_opts.encrypt_fn.clone(),
        index_cb: dst_opts.index_cb.clone(),
        want_checksum: dst_opts.want_checksum.clone(),
        want_server_side_checksum_type: dst_opts.want_server_side_checksum_type.clone(),
        preserve_e_tag: dst_opts.preserve_e_tag.clone(),
        replication_request: dst_opts.replication_request,
        replica_lock_reconcile: dst_opts.replica_lock_reconcile,
        data_movement: dst_opts.data_movement,
        replica_object_info: dst_opts.replica_object_info.clone(),
        replica_content_guard: dst_opts.replica_content_guard.clone(),
        ..Default::default()
    }
}

// The reader of the data of a copy. PutObjReader is shared (Arc) in ObjectInfo; PutObject needs exclusive access.
pub(super) fn exclusive_put_reader(src_info: &mut ObjectInfo) -> Arc<PutObjReader> {
    let mut reader = src_info.put_obj_reader.take().unwrap();
    if Arc::get_mut(&mut reader).is_none() {
        // TODO(compile): shared reader; sealMD5Fn (a non-Clone Box) cannot be carried over to the private copy
        reader = Arc::new(PutObjReader { reader: reader.reader.clone(), raw_reader: reader.raw_reader.clone(), checksum_reader: reader.checksum_reader.clone(), seal_md5_fn: None });
    }
    reader
}

// Keeps the first limit entries; whether it dropped some. No limit keeps all.
pub fn truncate_to(entries: &mut Vec<ObjectInfo>, limit: i32) -> bool {
    if limit > 0 && entries.len() > limit as usize {
        entries.truncate(limit as usize);
        return true;
    }
    false
}

// The objects and the prefixes that listed entries stand for.
pub fn split_listing(delimiter: &str, listed: &[ObjectInfo]) -> (Vec<ObjectInfo>, Vec<String>) {
    let mut objects: Vec<ObjectInfo> = Vec::new();
    let mut prefixes: Vec<String> = Vec::new();
    for entry in listed {
        if entry.is_dir && msgp::time_is_wire_zero(&entry.mod_time) && !delimiter.is_empty() {
            // Only add each once.
            // With slash delimiter we only get the directory once.
            if delimiter == SLASH_PATH_SEPARATOR || !prefixes.contains(&entry.name) {
                prefixes.push(entry.name.clone());
            }
        } else {
            objects.push(entry.clone());
        }
    }
    (objects, prefixes)
}

pub fn max_keys_plus_one(max_keys: i32, add_one: bool) -> i32 {
    let mut max_keys = max_keys;
    if max_keys < 0 || max_keys as i64 > MAX_OBJECT_LIST {
        max_keys = MAX_OBJECT_LIST as i32;
    }
    if add_one {
        max_keys += 1;
    }
    max_keys
}

// The marker with which the listing continues after the last entry of a truncated page.
pub(super) fn next_list_marker(last: &ObjectInfo, last_skipped_entry: &str, options: &ListPathOptions) -> String {
    let mut marker = last.name.clone();
    if last_skipped_entry > marker.as_str() {
        // An object hidden by ILM was found during a truncated listing. Set the next marker
        // as the last skipped entry if it is lexically higher loi.NextMarker as an optimization
        marker = last_skipped_entry.to_string();
    }
    if marker.is_empty() { marker } else { options.encode_marker(&marker) }
}

// The error of an upload that none of the pools knows.
pub(super) fn invalid_upload_id(upload: UploadRef<'_>) -> Error {
    InvalidUploadID {
        bucket: upload.bucket.to_string(),
        object: upload.object.to_string(),
        upload_id: upload.upload_id.to_string(),
    }.into()
}

// Whether the pool does not know the upload, so the next pool is to be asked.
pub(super) fn is_unknown_upload<T>(result: &Result<T>) -> bool {
    result.as_ref().is_err_and(|error| s3lite_errkit::find::<_, InvalidUploadID>(error).is_some())
}

// Sends an entry into the channel until the context ends; directories are ignored.
pub(super) async fn forward_entry(out: tokio::sync::mpsc::Sender<MetaCacheEntry>, ctx: Ctx, entry: MetaCacheEntry) {
    if entry.is_dir() {
        // Ignore directories.
        return;
    }
    tokio::select! {
        _ = out.send(entry) => {}
        _ = ctx.cancelled() => {}
    }
}

// The greatest of the quorums of the pools, which the first one stands for when it is zero.
pub(super) fn maximum_quorum(quorums: &[i32]) -> i32 {
    let mut maximum = 0;
    for &quorum in quorums {
        if maximum == 0 {
            maximum = quorum;
        }
        if quorum > maximum {
            maximum = quorum;
        }
    }
    maximum
}
