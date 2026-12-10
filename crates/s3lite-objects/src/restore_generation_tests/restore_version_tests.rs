use super::*;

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
