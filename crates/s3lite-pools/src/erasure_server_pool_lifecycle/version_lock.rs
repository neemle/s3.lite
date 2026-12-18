use crate::prelude::*;
use crate::*;
use crate::internal::bucket::object::lock as objectlock;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MergeRule, Revision as StoredRevision, VersionEntry};
use s3lite_time::Timestamp;
use s3lite_types::cmd::XlMetaSettings;
use s3lite_v1_meta::{drive_format, revised};
use crate::erasure_server_pool_lifecycle::drive_metas::DriveMetas;
use crate::erasure_server_pool_lifecycle::revision_tally::RevisionTally;

// The reference ctx.Err(): the context here is a CancellationToken
pub(super) fn context_error(ctx: &Ctx) -> Option<Error> {
    ctx.err().map(Into::into)
}

// shallowVersionIDs returns the IDs of the versions in metas that are not
// free versions, each once, nullVersionID for the null version.
pub fn shallow_version_i_ds(metas: &[Vec<VersionEntry>]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let mut seen: HashSet<[u8; 16]> = HashSet::new();
    for ver in metas.iter().flatten() {
        let id = ver.listed.id.0;
        if ver.flags.free_version || !seen.insert(id) {
            continue;
        }
        if id == [0u8; 16] {
            ids.push(NULL_VERSION_ID.to_string());
        } else {
            ids.push(uuid::Uuid::from_bytes(id).to_string());
        }
    }
    ids
}

// The version as the merge sees it, none when it is not the accepted revision of its version. The merge sees the version
// under the header of its accepted revision, which does not differ between the drives of a revision.
pub(super) fn accepted_version(ver: &VersionEntry, key: &Option<StoredRevision>, accepted: &HashMap<[u8; 16], StoredRevision>) -> Option<VersionEntry> {
    if ver.flags.free_version {
        return Some(ver.clone());
    }
    let accepted_key = accepted.get(&ver.listed.id.0).filter(|accepted_key| Some(**accepted_key) == *key)?;
    Some(revised(ver, accepted_key))
}

// authoritativeHistory returns the versions of the drives that answered, as
// merged newest first, when every version that is not a free version has a
// revision that at least majority drives and its readQuorum hold. It returns
// no versions when none is live, ErasureError::ReadQuorum when the drives
// cannot tell the history, and the error of ctx once it ends.
pub fn authoritative_history(ctx: &Ctx, drives: &DriveMetas, majority: usize, read_quorum: &dyn Fn(&VersionEntry) -> usize) -> Result<Option<Vec<VersionEntry>>> {
    let tally = RevisionTally::count(ctx, drives)?;
    let accepted = tally.accept(majority, read_quorum)?;
    let filtered = tally.accepted_versions(drives, &accepted);
    if let Some(err) = context_error(ctx) {
        return Err(err);
    }
    let lists: Vec<&[VersionEntry]> = filtered.iter().map(Vec::as_slice).collect();
    let format = drive_format(XlMetaSettings::default());
    let merged = format.merge(&lists, MergeRule { quorum: majority, strict: true, wanted: 0 });
    verify_merged(&format, &merged, &accepted)?;
    if accepted.is_empty() {
        return Ok(None);
    }
    Ok(Some(merged))
}

// The merge must hold each accepted revision once, and nothing else but free versions.
pub(super) fn verify_merged(format: &dyn MetadataFormat, merged: &[VersionEntry], accepted: &HashMap<[u8; 16], StoredRevision>) -> Result<()> {
    let mut emitted: HashSet<[u8; 16]> = HashSet::with_capacity(accepted.len());
    for ver in merged {
        if ver.flags.free_version {
            continue;
        }
        let id = ver.listed.id.0;
        match accepted.get(&id) {
            Some(key) if !emitted.contains(&id) && format.revision(ver) == *key => {}
            _ => return Err(anyhow::Error::new(ErasureError::ReadQuorum)),
        }
        emitted.insert(id);
    }
    if emitted.len() != accepted.len() {
        return Err(anyhow::Error::new(ErasureError::ReadQuorum));
    }
    Ok(())
}

// The error of an ILM decision that the history of the object cannot support.
pub(super) fn lifecycle_not_applicable() -> Error {
    anyhow::Error::new(LifecycleError::LifecycleNotApplicable)
}

// The version that the copies of one version ID stand for, as the evaluator sees it.
pub(super) fn logical_version(evaluator: &lifecycle::Evaluator, mut copies: Vec<PoolObjInfo>) -> Result<ObjectInfo> {
    // Copies with another ModTime are other writes of the version ID,
    // such as null versions written in several pools, not duplicates of
    // one write. The newest is the version. Data movement writes a new
    // data dir, so only ModTime tells the duplicates of a write apart.
    // An older write that is still protected keeps the whole object.
    let newest = copies.iter().take_while(|copy| copy.obj_info.mod_time == copies[0].obj_info.mod_time).count();
    for older in &copies[newest..] {
        let options = older.obj_info.to_lifecycle_opts();
        if evaluator.is_object_locked(&options) || evaluator.is_pending_replication(&options) {
            return Err(lifecycle_not_applicable());
        }
    }
    copies.truncate(newest);
    if copies.len() == 1 {
        return Ok(copies.swap_remove(0).obj_info);
    }
    // The copies must tell which protection is the newest, and no
    // copy may carry replication state that the merge would drop.
    if !lock_revisions_ordered(&copies) || !replication_states_agree(&copies) {
        return Err(lifecycle_not_applicable());
    }
    // Count the version once, but retain independently ordered lock
    // and tag revisions, including explicit removals, from every copy.
    let mut merged = merged_pool_object_info(&copies);
    set_lifecycle_lock_state(&mut merged.user_defined, &newest_lock_state(&copies));
    Ok(merged)
}

// The copies of the versions of an object, one group for each version ID, newest first.
pub(super) fn group_copies_by_version_id(copies: Vec<PoolObjInfo>) -> Vec<Vec<PoolObjInfo>> {
    let mut positions: HashMap<String, usize> = HashMap::with_capacity(copies.len());
    let mut groups: Vec<Vec<PoolObjInfo>> = Vec::new();
    for copy in copies {
        if let Some(&position) = positions.get(&copy.obj_info.version_id) {
            groups[position].push(copy);
            continue;
        }
        positions.insert(copy.obj_info.version_id.clone(), groups.len());
        groups.push(vec![copy]);
    }
    groups
}

// setLifecycleLockState sets state in metadata so that the evaluator reads
// it: lowercase keys take precedence over canonical ones.
pub fn set_lifecycle_lock_state(metadata: &mut HashMap<String, String>, state: &ObjectLockState) {
    let mut set = |canonical: &str, value: &str| {
        let lower = canonical.to_lowercase();
        let has_lower = metadata.contains_key(&lower);
        let has_canonical = metadata.contains_key(canonical);
        if !value.is_empty() || has_lower || has_canonical {
            metadata.insert(lower, value.to_string());
        }
    };
    set(objectlock::AMZ_OBJECT_LOCK_MODE, &state.mode);
    set(objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, &state.retain_until);
    set(&format!("{RESERVED_METADATA_PREFIX}{OBJECT_LOCK_RETENTION_TIMESTAMP}"), &state.retention_timestamp);
    set(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD, &state.legal_hold);
    set(&format!("{RESERVED_METADATA_PREFIX}{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP}"), &state.legal_hold_timestamp);
}

// newestLockState orders independently revised fields without weakening a
// COMPLIANCE retention that any copy still protects.
pub fn newest_lock_state(copies: &[PoolObjInfo]) -> ObjectLockState {
    reduce_pool_lock_state(copies, &lifecycle_lock_state)
}

// lockRevisionsOrdered reports whether the copies of a version agree on the
// legal hold and on the retention, each on its own, or carry revisions with
// distinct valid timestamps, so that the newest one is known.
pub fn lock_revisions_ordered(copies: &[PoolObjInfo]) -> bool {
    let states: Vec<ObjectLockState> = copies.iter().map(|copy| lifecycle_lock_state(&copy.obj_info.user_defined)).collect();
    revisions_ordered(states.iter().map(|state| (state.legal_hold.clone(), state.legal_hold_timestamp.clone())).collect())
        && revisions_ordered(states.iter().map(|state| (format!("{}\x00{}", state.mode, state.retain_until), state.retention_timestamp.clone())).collect())
}

// Whether the revisions (a value and its timestamp) of one field agree, or have distinct valid timestamps.
fn revisions_ordered(revisions: Vec<(String, String)>) -> bool {
    let stamps: HashMap<(String, String), String> = revisions.into_iter().map(|(value, stamp)| ((value, stamp.clone()), stamp)).collect();
    if stamps.len() == 1 {
        return true;
    }
    let mut seen: Vec<Timestamp> = Vec::with_capacity(stamps.len());
    for stamp in stamps.values() {
        let (revision_time, valid) = lock_revision_time(stamp);
        if !valid || seen.contains(&revision_time) {
            return false;
        }
        seen.push(revision_time);
    }
    true
}

// replicationStatesAgree reports whether the copies of a version carry the
// same replication and purge state. The per-target states are compared as
// parsed, regardless of their order.
pub fn replication_states_agree(copies: &[PoolObjInfo]) -> bool {
    let first = &copies[0].obj_info;
    for copy in &copies[1..] {
        let object_info = &copy.obj_info;
        if object_info.replication_status != first.replication_status || object_info.version_purge_status != first.version_purge_status ||
            replication_statuses_map(&object_info.replication_status_internal) != replication_statuses_map(&first.replication_status_internal) ||
            version_purge_statuses_map(&object_info.version_purge_status_internal) != version_purge_statuses_map(&first.version_purge_status_internal) {
            return false;
        }
    }
    true
}

// The options with which an ILM expiry of the version would delete it.
async fn read_expiry_options(buckets: &BucketsState, object_info: &ObjectInfo, event: &lifecycle::Event) -> ObjectOptions {
    ObjectOptions {
        expiration: ExpirationOptions { expire: true, ..Default::default() },
        version_id: object_info.version_id.clone(),
        versioned: buckets.bucket_versioning_sys.prefix_enabled(&object_info.bucket, &object_info.name).await,
        version_suspended: buckets.bucket_versioning_sys.prefix_suspended(&object_info.bucket, &object_info.name).await,
        delete_prefix: event.action.delete_all(),
        ..Default::default()
    }
}

// The version that the rule of ILM expires, with its event, among the versions of all pools.
fn expiring_version(versions: &[ObjectInfo], events: &[lifecycle::Event], version_id: &str) -> Option<(ObjectInfo, lifecycle::Event)> {
    let wanted = migration_version_key(version_id);
    let position = versions.iter().position(|version| migration_version_key(&version.version_id) == wanted)?;
    let event = &events[position];
    (event.action.delete() && !event.action.delete_restored()).then(|| (versions[position].clone(), event.clone()))
}

// recheckReadExpiry only rechecks a local ordinary-delete candidate. The
// global latest expiring does not authorize hiding a different version that
// GET/HEAD has already read. On an incomplete or rejected recheck, keep that
// successful read and do not queue an expiry, and count and trace the
// expiry as skipped by why, as the scanner reports an expiry it did not
// complete: the history could not be read, or the rule no longer applies
// with the versions in all pools. Leave response metadata intact.
pub async fn recheck_read_expiry(app: &AppState, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, oi: ObjectInfo, evt: lifecycle::Event) -> (ObjectInfo, lifecycle::Event) {
    let Some(pools) = object_api.as_any().downcast_ref::<ErasureServerPools>() else {
        return (oi, evt);
    };
    if !evt.action.delete() || evt.action.delete_restored() || !pools.expiry_needs_all_pools(&read_expiry_options(&app.buckets, &oi, &evt).await) {
        return (oi, evt);
    }
    let trace_fn = app.ilm.lifecycle_sys().trace(oi.clone());
    let (versions, events, error) = pools.lifecycle_events_all_pools(ctx, &oi.bucket, &encode_dir_object(&oi.name)).await;
    if error.is_none()
        && let Some(expiring) = expiring_version(&versions, &events, &oi.version_id)
    {
        return expiring;
    }
    let (mut reason, counted) = ilm_expiry_not_done(error.as_ref());
    if !counted {
        reason = ILM_INCOMPLETE_NOT_APPLICABLE.to_string();
    }
    app.ilm.ilm_incomplete.add(&reason);
    let mut fields: HashMap<String, String> = HashMap::new();
    fields.insert("result".to_string(), "skipped".to_string());
    fields.insert("reason".to_string(), reason);
    fields.insert("version-id".to_string(), oi.version_id.clone());
    trace_fn(ILM_EXPIRY, Some(fields), error.as_ref());
    (oi, lifecycle::Event { action: lifecycle::NONE_ACTION, ..Default::default() })
}
