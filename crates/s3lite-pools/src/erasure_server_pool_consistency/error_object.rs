use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::admin_types;
use crate::erasure_server_pool_consistency::migration_expired_version::MigrationExpiredVersion;

// Go stdlib errors: Is








// Go ctx.Err(): the context here is a CancellationToken
pub(super) fn context_error(ctx: &Ctx) -> Option<Error> {
    if ctx.is_cancelled() {
        Some(anyhow::Error::from(s3lite_ctx::CtxError::Canceled))
    } else {
        None
    }
}

// The error of a read of an object (or one of its versions) that no pool holds.
pub fn absent_object_error(bucket: &str, object: &str, version_id: &str) -> Error {
    if version_id.is_empty() {
        Error::new(ObjectNotFound { bucket: bucket.to_string(), object: decode_dir_object(object), ..Default::default() })
    } else {
        Error::new(VersionNotFound { bucket: bucket.to_string(), object: decode_dir_object(object), version_id: version_id.to_string(), ..Default::default() })
    }
}

// ilmDeletesVersionOnly reports whether the ILM action queued for a version
// that data movement skipped deletes that version and nothing else, rather
// than every version of the object or only the restored copy of a
// transitioned version. Such a version is passed to removeMovedVersions.
pub fn ilm_deletes_version_only(action: lifecycle::Action) -> bool {
    action == lifecycle::DELETE_ACTION || action == lifecycle::DELETE_VERSION_ACTION
}

pub fn is_expired_version(expired: &[MigrationExpiredVersion], version: &FileInfo) -> bool {
    expired.iter().any(|pending| {
        let file_info = &pending.version;
        file_info.version_id == version.version_id && file_info.mod_time == version.mod_time && file_info.deleted == version.deleted
    })
}

// reduceHealObjectResults picks the answer of erasureServerPools.HealObject from the per-pool results
// (go-src/cmd/erasure-server-pool.go): the first pool without error; else the first error that is not a
// 'not found', with that pool's result; else a 'not found' error together with a result that names the
// bucket/object/version, so a failed heal item still says what it was about. `object` is the encoded name.
pub fn reduce_heal_object_results(bucket: &str, object: &str, version_id: &str, results: Vec<admin_types::HealResultItem>, errs: Vec<Option<Error>>) -> (admin_types::HealResultItem, Option<Error>) {
    // Return the first nil error
    for (index, err) in errs.iter().enumerate() {
        if err.is_none() {
            return (results[index].clone(), None);
        }
    }

    // No pool returned a nil error, return the first non 'not found' error
    for (index, err) in errs.into_iter().enumerate() {
        let err = err.unwrap();
        if !is_err_object_not_found(&err) && !is_err_version_not_found(&err) {
            return (results[index].clone(), Some(err));
        }
    }

    let item = admin_types::HealResultItem { type_: admin_types::HEAL_ITEM_OBJECT, bucket: bucket.to_string(), object: object.to_string(), version_id: version_id.to_string(), ..Default::default() };

    // At this stage, all errors are 'not found'
    let (bucket, object) = (bucket.to_string(), object.to_string());
    let err: Error = if !version_id.is_empty() {
        VersionNotFound { bucket, object, version_id: version_id.to_string(), ..Default::default() }.into()
    } else {
        ObjectNotFound { bucket, object, ..Default::default() }.into()
    };
    (item, Some(err))
}

// mergePoolLockState resolves each independently ordered field. An ordered
// removal is a value in its own right; an absent unordered field is not one.
pub fn merge_pool_lock_state(copies: &[PoolObjInfo]) -> ObjectLockState {
    reduce_pool_lock_state(copies, &stored_object_lock_state)
}

pub fn replace_object_lock_metadata(metadata: &mut HashMap<String, String>, state: &ObjectLockState) {
    for key in [
        xhttp::AMZ_OBJECT_LOCK_MODE.to_lowercase(), xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_lowercase(),
        xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_lowercase(),
        format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}"),
        format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP}"),
    ] {
        // Metadata updates use maps.Copy at the set layer. Empty values also
        // clear a previous value there, including timestamp-only removals.
        if metadata.contains_key(&key) {
            metadata.insert(key, "".to_string());
        }
    }
    state.restore_retention(metadata);
    state.restore_legal_hold(metadata);
}

pub fn merged_pool_object_info(copies: &[PoolObjInfo]) -> ObjectInfo {
    let mut merged = copies[0].obj_info.clone();
    // maps.Clone: oi.UserDefined was cloned above; a nil map becomes an empty one
    replace_object_lock_metadata(&mut merged.user_defined, &merge_pool_lock_state(copies));
    let timestamp_key = tagging_timestamp_key();
    for copy in &copies[1..] {
        let timestamp = copy.obj_info.user_defined.get(&timestamp_key).cloned().unwrap_or_default();
        let stamp = time_parse_rfc3339_nano(&timestamp).unwrap_or_else(|_| time_zero());
        if older_than(&merged.user_defined.get(&timestamp_key).cloned().unwrap_or_default(), stamp) {
            merged.user_defined.insert(timestamp_key.clone(), timestamp);
            merged.user_tags = copy.obj_info.user_tags.clone();
        }
    }
    merged
}

pub fn replica_copies_info(copies: &[PoolObjInfo], err: Option<Error>, bucket: &str, object: &str, version_id: &str) -> Result<ObjectInfo> {
    if let Some(err) = err {
        return Err(err);
    }
    if copies[0].obj_info.delete_marker {
        // Go returns copies[0].ObjInfo together with the MethodNotAllowed error
        return Err(with_object_info(copies[0].obj_info.clone(), Error::new(MethodNotAllowed { bucket: bucket.to_string(), object: decode_dir_object(object), version_id: version_id.to_string(), ..Default::default() })));
    }
    Ok(merged_pool_object_info(copies))
}

// What a metadata update changes: the new and changed entries with their values, the removed ones as empty values.
pub(super) fn changed_metadata(before: &HashMap<String, String>, after: &HashMap<String, String>) -> HashMap<String, String> {
    let mut changes: HashMap<String, String> = HashMap::new();
    for (key, value) in after {
        if before.get(key) != Some(value) {
            changes.insert(key.clone(), value.clone());
        }
    }
    for key in before.keys() {
        if !after.contains_key(key) {
            changes.insert(key.clone(), "".to_string());
        }
    }
    changes
}

// A restored version still owns its tier reference even while IsRemote is
// false. Only the last copy of a reference may schedule its contents for GC.
pub fn shares_tier_object(oi: &ObjectInfo, copies: &[PoolObjInfo]) -> bool {
    let r#ref = &oi.transitioned_object;
    if r#ref.status != lifecycle::TRANSITION_COMPLETE {
        return false;
    }
    for copy in copies {
        let other = &copy.obj_info.transitioned_object;
        if other.status == lifecycle::TRANSITION_COMPLETE && r#ref.tier == other.tier && r#ref.name == other.name && r#ref.version_id == other.version_id {
            return true;
        }
    }
    false
}
