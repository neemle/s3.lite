use crate::internal::http as xhttp;
use crate::object_version_revision_tests::object_info;
use crate::*;
use s3lite_ctx::Ctx;
use std::{collections::HashMap, sync::Arc};

mod bulk_deletes;
pub(crate) mod drive;
mod drive_reports;
pub(crate) mod lifecycle_policy;
mod metadata_copy;
mod metacache_listing;
mod namespace_scan;
mod object_audit;
mod object_delete;
mod object_expiry;
mod object_healing;
mod object_lookup;
mod object_metadata;
mod object_reads;
pub(super) mod object_upload;
mod overwrite_tests;
mod replica_io;
mod shard_writes;

fn drive_with(mut info: FileInfo, position: usize) -> Arc<drive::MetadataDrive> {
    info.erasure.index = info.erasure.distribution[position];
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info).unwrap();
    Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).unwrap())))
}

pub(super) fn missing_version() -> Option<Arc<dyn StorageAPI>> {
    Some(Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
}

pub(super) fn erasure_set(disks: Vec<Option<Arc<dyn StorageAPI>>>) -> ErasureObjects {
    ErasureObjects {
        set_drive_count: disks.len(),
        default_parity_count: 2,
        set_index: 0,
        pool_index: 0,
        get_disks: Arc::new(move || disks.clone()),
        get_lockers: Arc::new(|| (Vec::new(), String::new())),
        get_endpoints: Arc::new(Vec::new),
        get_endpoint_strings: Arc::new(Vec::new),
        ns_mutex: new_ns_lock(false),
        deps: ObjectLayerDeps::standalone(),
    }
}

pub(super) fn erasure_set_with_version(info: &FileInfo) -> ErasureObjects {
    let disks = (0..4)
        .map(|position| {
            let drive: Arc<dyn StorageAPI> = drive_with(info.clone(), position);
            Some(drive)
        })
        .collect();
    erasure_set(disks)
}

// Four drives holding the same version whose copies disagree about the size of the part they hold.
// The parity quorum is reached; the content hash of the copies never is.
pub(super) fn diverging_part_copies(info: &FileInfo) -> ErasureObjects {
    let disks = (0..4)
        .map(|position| {
            let mut copy = info.clone();
            copy.parts[0].size = info.size + position as i64;
            let drive: Arc<dyn StorageAPI> = drive_with(copy, position);
            Some(drive)
        })
        .collect();
    erasure_set(disks)
}

pub(crate) fn erasure_set_with_storage_class(disks: Vec<Option<Arc<dyn StorageAPI>>>, parity: i32) -> ErasureObjects {
    let set = erasure_set(disks);
    let mut deps = (*set.deps).clone();
    let mut configured = crate::internal::config::storageclass::Config::default();
    configured.update(crate::internal::config::storageclass::Config::default());
    configured.standard.parity = parity;
    deps.storage_class = s3lite_ports::hubs::runtime::ConfigView::fixed(configured);
    ErasureObjects { deps: Arc::new(deps), ..set }
}

// A capacity-optimized class uses the configured parity as it stands: no upgrade for offline drives
// and no cap at half the set, so a parity of the whole set leaves no data drive.
pub(crate) fn erasure_set_capacity_class(disks: Vec<Option<Arc<dyn StorageAPI>>>, parity: i32) -> ErasureObjects {
    let set = erasure_set_with_storage_class(disks, parity);
    let mut deps = (*set.deps).clone();
    let mut configured = crate::internal::config::storageclass::Config::default();
    configured.update(crate::internal::config::storageclass::Config::default());
    configured.standard.parity = parity;
    configured.optimize = "capacity".to_string();
    deps.storage_class = s3lite_ports::hubs::runtime::ConfigView::fixed(configured);
    ErasureObjects { deps: Arc::new(deps), ..set }
}
fn address(info: &FileInfo) -> VersionRef<'_> {
    VersionRef {
        bucket: "reports",
        object: "report.csv",
        version_id: &info.version_id,
    }
}

#[tokio::test]
async fn restore_reads_use_the_agreed_object_generation_and_exclude_other_metadata() {
    let mut agreed = object_info();
    agreed.metadata.insert("content-type".into(), "text/csv".into());
    let mut divergent = agreed.clone();
    divergent
        .metadata
        .insert("content-type".into(), "application/octet-stream".into());
    let set = erasure_set(vec![
        Some(drive_with(agreed.clone(), 0)),
        Some(drive_with(divergent, 1)),
        Some(drive_with(agreed.clone(), 2)),
        Some(drive_with(agreed.clone(), 3)),
    ]);

    let generation = set
        .read_restore_generation(&Ctx::background(), address(&agreed))
        .await
        .unwrap();
    assert!(!generation.split);
    assert_eq!(generation.fi.version_id, agreed.version_id);
    assert_eq!(generation.fi.metadata["content-type"], "text/csv");
    assert!(generation.disks[0].is_some());
    assert!(generation.disks[1].is_none());
    assert!(generation.disks[2].is_some());
    assert!(generation.disks[3].is_some());
    assert!(
        generation.revs[1].is_some(),
        "the other on-disk revision remains visible for comparison"
    );
}

#[tokio::test]
async fn a_partial_restore_status_write_keeps_its_marker_without_changing_the_base_generation() {
    let base = object_info();
    let mut marked = base.clone();
    marked
        .metadata
        .insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
    marked.metadata.insert(RESTORE_ATTEMPT_KEY.into(), "request-1".into());
    let set = erasure_set(vec![
        Some(drive_with(base.clone(), 0)),
        Some(drive_with(marked, 1)),
        None,
        Some(drive_with(base.clone(), 3)),
    ]);

    let generation = set
        .read_restore_generation(&Ctx::background(), address(&base))
        .await
        .unwrap();
    assert!(generation.split);
    assert!(generation.fi.is_valid());
    assert_eq!(generation.fi.version_id, base.version_id);
    assert!(!generation.fi.metadata.contains_key(xhttp::AMZ_RESTORE));
    assert!(!generation.fi.metadata.contains_key(RESTORE_ATTEMPT_KEY));
    assert_eq!(generation.ongoing, HashMap::from([("request-1".to_owned(), true)]));
    assert!(generation.disks[2].is_none());
}

#[tokio::test]
async fn only_the_sole_ongoing_attempt_owns_a_split_restore_generation() {
    use crate::internal::bucket::lifecycle::TRANSITION_COMPLETE;

    let mut base = object_info();
    base.transition_status = TRANSITION_COMPLETE.into();
    let ctx = Ctx::background();
    let info = base.to_object_info(&s3lite_types::cmd::NoDecrypter, "reports", "report.csv", false);
    let restore = new_restore_attempt(&info);
    let competing = new_restore_attempt(&info);
    let marker = |attempt: &RestoreAttempt| {
        let mut marked = base.clone();
        marked.metadata.insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
        marked.metadata.insert(RESTORE_ATTEMPT_KEY.into(), attempt.id.clone());
        marked
    };
    let sole = erasure_set(vec![
        Some(drive_with(base.clone(), 0)),
        Some(drive_with(marker(&restore), 1)),
        Some(drive_with(base.clone(), 2)),
        None,
    ]);
    let generation = sole.read_restore_generation(&ctx, address(&base)).await.unwrap();
    assert!(generation.split);
    assert!(restore.owns_generation(&generation, "reports", "report.csv"));
    assert!(!competing.owns_generation(&generation, "reports", "report.csv"));

    let conflict = erasure_set(vec![
        Some(drive_with(base.clone(), 0)),
        Some(drive_with(marker(&restore), 1)),
        Some(drive_with(marker(&competing), 2)),
        None,
    ]);
    let generation = conflict.read_restore_generation(&ctx, address(&base)).await.unwrap();
    assert!(generation.split);
    assert!(!restore.owns_generation(&generation, "reports", "report.csv"));
    assert!(!competing.owns_generation(&generation, "reports", "report.csv"));

    let mut overwritten = info;
    overwritten.e_tag = "replacement".into();
    let stale = new_restore_attempt(&overwritten);
    assert!(!stale.owns_generation(&generation, "reports", "report.csv"));
}

#[tokio::test(start_paused = true)]
async fn a_restore_retry_waits_for_the_delay_and_stops_on_shutdown() {
    use std::time::Duration;

    let ctx = Ctx::background();
    let delay = Duration::from_secs(15);
    let start = tokio::time::Instant::now();
    assert!(sleep_unless_cancelled(&ctx, delay).await);
    assert_eq!(start.elapsed(), delay);

    let start = tokio::time::Instant::now();
    let (waited, ()) = tokio::join!(sleep_unless_cancelled(&ctx, delay), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        ctx.cancel();
    });
    assert!(!waited);
    assert_eq!(start.elapsed(), Duration::from_secs(1));
}

#[tokio::test]
async fn missing_versions_are_distinguished_from_unavailable_quorum() {
    let info = object_info();
    let version = address(&info);
    let ctx = Ctx::background();
    let absent = erasure_set(vec![
        Some(drive_with(info.clone(), 0)),
        missing_version(),
        missing_version(),
        missing_version(),
    ]);
    let error = absent.read_restore_generation(&ctx, version).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::FileVersionNotFound));
    let unavailable = erasure_set(vec![Some(drive_with(info.clone(), 0)), missing_version(), None, None]);
    let error = unavailable.read_restore_generation(&ctx, version).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum));
}

#[tokio::test]
async fn clearing_a_legacy_restore_marker_preserves_the_revision_time_and_user_metadata() {
    let mut info = object_info();
    info.metadata.insert("content-type".into(), "text/csv".into());
    info.metadata
        .insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
    let set = erasure_set_with_version(&info);
    let ctx = Ctx::background();
    let version = address(&info);

    set.clear_restore_status(&ctx, version, None).await.unwrap();
    let restored = set.read_restore_generation(&ctx, version).await.unwrap();
    assert_eq!(restored.fi.mod_time, info.mod_time);
    assert_eq!(restored.fi.metadata["content-type"], "text/csv");
    assert!(!restored.fi.metadata.contains_key(xhttp::AMZ_RESTORE));
    assert!(restored.drives.iter().all(|drive| drive.is_valid()));
    set.clear_restore_status(&ctx, version, None).await.unwrap();
}

#[tokio::test]
async fn a_restore_status_write_that_loses_quorum_puts_the_original_generation_back() {
    let mut info = object_info();
    info.metadata.insert("content-type".into(), "text/csv".into());
    info.metadata
        .insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
    let disks: Vec<_> = (0..4).map(|position| drive_with(info.clone(), position)).collect();
    disks[0].fail_next_write();
    disks[1].fail_next_write();
    let set = erasure_set(
        disks
            .into_iter()
            .map(|drive| {
                let drive: Arc<dyn StorageAPI> = drive;
                Some(drive)
            })
            .collect(),
    );
    let ctx = Ctx::background();
    let version = address(&info);

    let error = set.clear_restore_status(&ctx, version, None).await.unwrap_err();
    assert!(error.downcast_ref::<InsufficientWriteQuorum>().is_some(), "{error:#}");
    let current = set.read_restore_generation(&ctx, version).await.unwrap();
    assert!(!current.split);
    assert_eq!(current.fi.metadata[xhttp::AMZ_RESTORE], "ongoing-request=\"true\"");
    assert!(
        current
            .drives
            .iter()
            .all(|drive| drive.metadata.get(xhttp::AMZ_RESTORE) == info.metadata.get(xhttp::AMZ_RESTORE))
    );

    set.clear_restore_status(&ctx, version, None).await.unwrap();
    let current = set.read_restore_generation(&ctx, version).await.unwrap();
    assert!(!current.fi.metadata.contains_key(xhttp::AMZ_RESTORE));
}

#[tokio::test]
async fn a_restore_without_a_version_resolves_the_current_null_version() {
    let mut info = object_info();
    info.version_id.clear();
    let set = erasure_set_with_version(&info);
    let generation = set
        .read_restore_generation(&Ctx::background(), address(&info))
        .await
        .unwrap();
    assert_eq!(restore_version_id(&generation.fi.version_id), NULL_VERSION_ID);
    assert_eq!(generation.fi.mod_time, info.mod_time);
    assert!(generation.disks.iter().all(Option::is_some));
}

#[tokio::test]
async fn a_restore_cleanup_queued_for_a_deleted_version_leaves_the_new_version_untouched() {
    let mut latest = object_info();
    latest.metadata.insert("content-type".into(), "text/csv".into());
    let mut older = latest.clone();
    older.version_id = "9e998892-ac66-4bc1-bae8-b2ef57a52ca1".into();
    older.mod_time = latest.mod_time - std::time::Duration::from_secs(60);
    let set = object_expiry::set_with_history(&latest, &older).await;
    let version = address(&older);
    let options = ObjectOptions {
        version_id: older.version_id.clone(),
        versioned: true,
        ..Default::default()
    };
    set.delete_object(version.bucket, version.object, options).await.unwrap();

    let ctx = Ctx::background();
    let lock = set.new_ns_lock(version.bucket, version.object);
    let held = lock.get_lock(&ctx, &set.deps.operation_timeout).await.unwrap();
    let _release = scopeguard::guard((lock, held), |(lock, held)| lock.unlock_exclusive(held));
    let error = set.clear_restore_status(&ctx, version, None).await.unwrap_err();
    assert!(is_err_version_not_found(&error), "{error:#}");
    let current = set.read_restore_generation(&ctx, address(&latest)).await.unwrap();
    assert_eq!(current.fi.version_id, latest.version_id);
    assert_eq!(current.fi.mod_time, latest.mod_time);
    assert_eq!(current.fi.metadata["content-type"], "text/csv");
}

#[tokio::test]
async fn restore_cleanup_leaves_the_current_attempt_in_charge() {
    let mut info = object_info();
    info.transition_status = internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
    info.transition_tier = "archive".into();
    info.transitioned_obj_name = "archive-key".into();
    info.transition_version_id = "remote-revision-1".into();
    info.metadata
        .insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
    let current = new_restore_attempt(&info.to_object_info(&NoDecrypter, "reports", "report.csv", true));
    info.metadata.insert(RESTORE_ATTEMPT_KEY.into(), current.id.clone());
    let set = erasure_set_with_version(&info);
    let ctx = Ctx::background();
    let version = address(&info);
    let lock = set.new_ns_lock(version.bucket, version.object);
    let locked = lock.get_lock(&ctx, &set.deps.operation_timeout).await.unwrap();
    let _release = scopeguard::guard((lock, locked), |(lock, held)| lock.unlock_exclusive(held));

    let previous_revision = RestoreAttempt {
        mod_time: current.mod_time - std::time::Duration::from_secs(1),
        ..current.clone()
    };
    set.clear_restore_status(&ctx, version, Some(&previous_revision))
        .await
        .unwrap();
    let other_attempt = RestoreAttempt {
        id: uuid::Uuid::new_v4().to_string(),
        ..current.clone()
    };
    set.clear_restore_status(&ctx, version, Some(&other_attempt))
        .await
        .unwrap();
    let before = set.read_restore_generation(&ctx, version).await.unwrap();
    assert!(current.owns_generation(&before, version.bucket, version.object));
    assert!(!other_attempt.owns_generation(&before, version.bucket, version.object));

    set.clear_restore_status(&ctx, version, Some(&current)).await.unwrap();
    let after = set.read_restore_generation(&ctx, version).await.unwrap();
    assert!(!current.owns_generation(&after, version.bucket, version.object));
    assert_eq!(after.fi.mod_time, info.mod_time);
    assert_eq!(after.fi.transition_version_id, info.transition_version_id);
}

#[tokio::test]
async fn a_restore_requires_the_versions_erasure_quorum_even_after_a_drive_majority() {
    let mut info = object_info();
    info.erasure = new_file_info("report.csv", 6, 2).erasure;
    let first_five: Vec<Option<Arc<dyn StorageAPI>>> = (0..5).map(|index| {
        Some(drive_with(info.clone(), index) as Arc<dyn StorageAPI>)
    }).collect();
    let mut disks = first_five.clone();
    disks.extend([missing_version(), missing_version(), missing_version()]);
    let degraded = erasure_set(disks);
    let ctx = Ctx::background();
    let version = address(&info);
    let error = degraded.read_restore_generation(&ctx, version).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "{error:#}");

    let mut disks = first_five;
    disks.extend([Some(drive_with(info.clone(), 5) as Arc<dyn StorageAPI>), missing_version(), missing_version()]);
    let restored = erasure_set(disks).read_restore_generation(&ctx, version).await.unwrap();
    assert_eq!(restored.fi.version_id, info.version_id);
    assert_eq!(restored.fi.erasure.data_blocks, 6);
    assert_eq!(restored.disks.iter().flatten().count(), 6);
}

#[tokio::test]
async fn a_restore_status_update_returns_a_delete_marker_without_invoking_the_editor() {
    let mut marker = object_info();
    marker.deleted = true;
    let set = erasure_set_with_version(&marker);
    let ctx = Ctx::background();
    let version = address(&marker);
    let (status, error) = set.update_restore_status(&ctx, version, &mut |_, _, _| {
        panic!("a restore status editor requires a stored object version")
    }).await;
    let error = error.unwrap();
    assert!(is_err_method_not_allowed(&error));
    assert!(version_is_gone(&error), "a reset of a delete marker is skipped, not retried");
    assert!(status.delete_marker);
    assert_eq!(status.version_id, marker.version_id);
    let again = set.read_restore_generation(&ctx, version).await.unwrap();
    assert!(again.fi.deleted);
    assert_eq!(again.fi.mod_time, marker.mod_time);
}

#[test]
fn a_drive_that_holds_no_record_of_a_version_is_absent_rather_than_gone() {
    let no_version: anyhow::Error = anyhow::Error::new(StorageError::FileVersionNotFound);
    let no_file: anyhow::Error = anyhow::Error::new(StorageError::FileNotFound);
    assert!(version_is_absent(&no_version), "the drive never recorded this version");
    assert!(version_is_absent(&no_file), "the drive holds no object directory at all");

    let no_bucket: anyhow::Error = anyhow::Error::new(StorageError::VolumeNotFound);
    assert!(!version_is_absent(&no_bucket), "a missing bucket is not a drive without the record");
    let unreadable = anyhow::Error::new(InsufficientReadQuorum::default());
    assert!(!version_is_absent(&unreadable), "a drive that could not be read may still hold the version");
}

#[test]
fn a_version_that_is_gone_leaves_no_restore_marker_to_clear() {
    assert!(version_is_gone(&anyhow::Error::new(StorageError::FileNotFound)), "the object is gone");
    assert!(version_is_gone(&anyhow::Error::new(StorageError::FileVersionNotFound)), "the version is gone");
    assert!(version_is_gone(&anyhow::Error::new(StorageError::VolumeNotFound)), "the bucket is gone");
    let addressed = to_object_err(RequestError::MethodNotAllowed.into(), &["bucket", "object"]);
    assert!(version_is_gone(&addressed), "the version of a delete marker cannot be addressed");

    let unreadable = anyhow::Error::new(InsufficientReadQuorum::default());
    assert!(!version_is_gone(&unreadable), "an unreadable drive is not a gone version: its marker must stay");
}
#[tokio::test]
async fn a_drive_whose_record_is_not_a_metadata_file_holds_no_revision_of_the_version() {
    let info = object_info();
    let mut disks: Vec<Option<Arc<dyn StorageAPI>>> = (0..3)
        .map(|position| Some(drive_with(info.clone(), position) as Arc<dyn StorageAPI>))
        .collect();
    disks.push(Some(Arc::new(drive::MetadataDrive::new(Ok(b"not a metadata record".to_vec()))) as Arc<dyn StorageAPI>));
    let set = erasure_set(disks);
    let ctx = Ctx::background();

    let generation = set.read_restore_generation(&ctx, address(&info)).await.unwrap();

    assert_eq!(generation.fi.version_id, info.version_id, "the three readable drives still carry the version");
    assert!(generation.disks[3].is_none(), "a drive whose record cannot be parsed holds no revision of it");
    assert!(!generation.drives[3].is_valid(), "and it is not written back as though it did");
}

#[tokio::test]
async fn a_restore_status_no_drive_will_take_is_put_back_and_reported_once() {
    let info = object_info();
    let drives: Vec<Arc<drive::MetadataDrive>> = (0..4).map(|position| drive_with(info.clone(), position)).collect();
    for drive in &drives {
        drive.refuse_writes(StorageError::FaultyDisk);
    }
    let set = erasure_set(drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect());
    let ctx = Ctx::background();
    let version = address(&info);

    let (status, error) = set.update_restore_status(&ctx, version, &mut |_, metadata, _| {
        metadata.insert("x-restore-attempt".into(), "first".into());
        Ok(())
    }).await;
    let error = error.expect("no drive took the new status");

    assert!(error.downcast_ref::<InsufficientWriteQuorum>().is_some(), "the caller gets the lost write quorum, never the failed put-back: {error:#}");
    assert_eq!(status.mod_time, info.mod_time, "the version keeps the status it had");
    for drive in &drives {
        assert_eq!(drive.write_attempts(), 2, "the failed write is followed by exactly one attempt to put the generation back");
    }

    let after = set.read_restore_generation(&ctx, version).await.unwrap();
    assert!(!after.fi.metadata.contains_key("x-restore-attempt"), "the drives still hold the status they had before");
}

#[tokio::test]
async fn a_restore_status_update_writes_only_to_the_drives_that_hold_the_generation() {
    let info = object_info();
    let mut disks: Vec<Option<Arc<dyn StorageAPI>>> = (0..3)
        .map(|position| Some(drive_with(info.clone(), position) as Arc<dyn StorageAPI>))
        .collect();
    disks.push(None);
    let set = erasure_set(disks);
    let ctx = Ctx::background();
    let version = address(&info);

    let (status, error) = set.update_restore_status(&ctx, version, &mut |_, metadata, _| {
        metadata.insert("x-restore-attempt".into(), "first".into());
        Ok(())
    }).await;
    assert!(error.is_none(), "the three drives that hold it are enough: {error:?}");
    assert_eq!(status.version_id, info.version_id);

    let after = set.read_restore_generation(&ctx, version).await.unwrap();
    assert_eq!(after.fi.metadata.get("x-restore-attempt").map(String::as_str), Some("first"), "the drives that hold the generation took the new status");
}

#[tokio::test]
async fn a_split_restore_generation_carries_the_attempts_the_drives_recorded() {
    let base = object_info();
    let mut marked = base.clone();
    marked.metadata.insert(xhttp::AMZ_RESTORE.into(), r#"ongoing-request="true""#.into());
    marked.metadata.insert(RESTORE_ATTEMPT_KEY.into(), "request-1".into());
    let set = erasure_set(vec![
        Some(drive_with(base.clone(), 0)),
        Some(drive_with(marked, 1)),
        None,
        Some(drive_with(base.clone(), 3)),
    ]);
    let ctx = Ctx::background();
    let version = address(&base);

    let seen = std::sync::Mutex::new(Vec::new());
    let (status, error) = set
        .update_restore_status(&ctx, version, &mut |_, _, ongoing| {
            *seen.lock().unwrap() = ongoing.iter().map(|(attempt, running)| (attempt.clone(), *running)).collect();
            Ok(())
        })
        .await;
    assert!(error.is_none(), "the three drives that hold the generation take the update: {error:?}");
    assert_eq!(status.version_id, base.version_id);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [("request-1".to_string(), true)],
        "the drives disagree about the restore status, so the attempts they recorded govern: the agreed copy knows of none"
    );
}
#[tokio::test]
async fn a_version_whose_erasure_distribution_is_broken_never_becomes_a_generation() {
    // A drive whose copy carries an erasure distribution that does not match its block counts is a real
    // state: the writer never looks at it. XlMetaV2::add_version
    // (s3lite-types/cmd/xl_storage_format_v2/xl_meta_v2_add_shared.rs:90) refuses only a version whose
    // XlMetaV2Version::valid (xl_meta_v2_version.rs:41) is false, and that asks the erasure and bitrot
    // algorithms, is_xl_meta_erasure_info_valid(erasure_m, erasure_n) (xl_storage_format_v1/xl_meta.rs:14,
    // data >= parity > 0) and the mod time - never the index or the distribution. Healing names the
    // condition: erasure_healing_common/meta_corrupted.rs:23 calls a copy with distribution.len() !=
    // ndisks one whose erasure distribution is broken. The restore read fails closed on it at the quorum
    // step: VersionQuorum::read_quorum (object_version_revision.rs:54) asks object_quorum_from_meta,
    // whose list_object_parities (s3lite-erasure/cmd/erasure_metadata/object_quorum.rs:193) marks an
    // invalid copy -1, so common_parity answers -1, the revision counts as unreadable and no revision
    // reaches the assembly of restore_generation.rs:179.
    let base = object_info();
    let disks = (0..4)
        .map(|position| {
            let mut broken = base.clone();
            broken.erasure.distribution = vec![1, 2, 3];
            broken.erasure.index = position + 1;
            let mut metadata = XlMetaV2::default();
            metadata.add_version(broken).unwrap();
            let drive: Arc<dyn StorageAPI> = Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).unwrap())));
            Some(drive)
        })
        .collect();
    let set = erasure_set(disks);
    let ctx = Ctx::background();

    let error = match set.read_restore_generation(&ctx, address(&base)).await {
        Ok(generation) => panic!("four drives holding a version whose distribution does not match its blocks made a generation: {:?}", generation.fi.erasure.distribution),
        Err(error) => error,
    };

    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "the set refuses the revision instead of assembling a generation it cannot use: {error:#}");
}

// Four drives agree on one revision whose copies carry an erasure index outside the distribution, the
// way a copy carried over from a set of another size arrives. The revision key leaves the index out
// (object_version_revision.rs:66), so the drives do agree - and the revision is still refused: the
// quorum step asks FileInfo::is_valid (s3lite-types/cmd/storage_datatypes/file_info_impls.rs:76) for
// every copy (object_quorum.rs:194 list_object_parities), which names an index outside 1..=data+parity
// an invalid copy, so no parity is common and no revision reaches the assembly of a generation.
fn drive_with_index_outside_the_layout(info: &FileInfo) -> Arc<drive::MetadataDrive> {
    let mut stored = info.clone();
    stored.erasure.index = stored.erasure.distribution.len() + 1;
    let mut metadata = XlMetaV2::default();
    metadata.add_version(stored).unwrap();
    Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).unwrap())))
}

#[tokio::test]
async fn a_version_whose_drives_agree_on_a_layout_that_is_not_usable_is_refused() {
    let agreed = object_info();
    let set = erasure_set(
        (0..4)
            .map(|_| Some(drive_with_index_outside_the_layout(&agreed) as Arc<dyn StorageAPI>))
            .collect(),
    );

    let Err(error) = set.read_restore_generation(&Ctx::background(), address(&agreed)).await else {
        panic!("a version no read can be planned from must not be handed out");
    };
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "the assembled generation is refused: {error:#}");
}
// A pool built with S3LITE_STORAGE_CLASS_STANDARD=EC:0 answers the metadata quorum without ever looking at
// the copies: parse_storage_class rejects only a negative parity (validate_parity.rs:39) and validate_parity
// notes that minParityDrives is 0, the value reaches the pool at pools_builder.rs:26 and every set gets it as
// default_parity_count (erasure_sets_init.rs:73). object_quorum_from_meta then returns the whole set as the
// read quorum before list_object_parities runs (object_quorum.rs:230), so a revision whose copies are not
// readable passes DriveRevisions::accepted. The assembly is what refuses it: no drive hands back a FileInfo
// that FileInfo::is_valid (file_info_impls.rs:76) accepts, so read_restore_generation fails closed with
// ReadQuorum instead of handing out a generation with no version in it.
fn erasure_set_without_parity_drives(disks: Vec<Option<Arc<dyn StorageAPI>>>) -> ErasureObjects {
    ErasureObjects { default_parity_count: 0, ..erasure_set(disks) }
}

#[tokio::test]
async fn a_set_without_parity_drives_still_refuses_a_generation_it_cannot_read() {
    let base = object_info();
    // One copy, held by every drive: its erasure distribution does not add up to its block counts, so the
    // version is undecodable as data but the set configured without parity drives never asks.
    let mut unreadable = base.clone();
    unreadable.erasure.distribution = vec![1, 2, 3];
    let mut metadata = XlMetaV2::default();
    metadata.add_version(unreadable).unwrap();
    let held: Arc<dyn StorageAPI> = Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).unwrap())));
    let set = erasure_set_without_parity_drives((0..4).map(|_| Some(held.clone())).collect());

    let Err(error) = set.read_restore_generation(&Ctx::background(), address(&base)).await else {
        panic!("four drives holding a copy whose erasure layout does not add up made a generation");
    };
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "the assembly of the generation refuses the revision: {error:#}");
}
