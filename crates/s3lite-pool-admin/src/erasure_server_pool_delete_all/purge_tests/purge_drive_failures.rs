use super::*;

#[tokio::test]
async fn a_batch_cannot_delete_an_older_version_that_its_submitter_cannot_access() {
    let (pools, disks) = purge_fixture(true);
    let mut options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    options.delete_all_authorize = Some(Arc::new(|versions| {
        Box::pin(async move {
            assert_eq!(versions.len(), 2);
            assert!(versions.iter().any(|version| version.version_id == MARKER));
            assert!(versions.iter().any(|version| version.version_id == OLD));
            anyhow::bail!("batch submitter cannot delete the older version")
        })
    }));
    let error = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap_err();

    assert_eq!(error.to_string(), "batch submitter cannot delete the older version");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn a_purge_retries_the_drive_that_temporarily_failed_after_write_quorum() {
    let (pools, disks) = purge_fixture(true);
    disks[0].delete_failures.lock().push_back(StorageError::FaultyDisk);
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap();

    for disk in disks {
        assert_eq!(&*disk.deleted_versions.lock(), &[OLD, MARKER]);
    }
}

#[tokio::test]
async fn losing_write_quorum_keeps_newer_versions_available_for_a_retry() {
    let (pools, disks) = purge_fixture(true);
    for disk in &disks[0..2] {
        disk.delete_failures.lock().push_back(StorageError::FaultyDisk);
    }
    let mut options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    let result = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    options.delete_all_result = Some(result.clone());
    let failure = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap_err();

    assert!(crate::is_err_write_quorum(&failure), "{failure:#}");
    let state = result.lock();
    assert_eq!((state.started, state.complete, state.removed), (true, false, 0));
    assert!(
        disks
            .iter()
            .all(|disk| !disk.deleted_versions.lock().contains(&MARKER.into()))
    );
}

#[tokio::test]
async fn cancellation_after_authorization_stops_a_purge_before_deleting_a_version() {
    let (pools, disks) = purge_fixture(true);
    let ctx = Ctx::background().child();
    let mut options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    let cancellation = ctx.clone();
    options.delete_all_authorize = Some(Arc::new(move |_| {
        let cancellation = cancellation.clone();
        Box::pin(async move {
            cancellation.cancel();
            Ok(())
        })
    }));
    let failure = pools.delete_object(&ctx, BUCKET, OBJECT, options).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&failure));
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

const EXPIRE_ALL: &str = r#"<LifecycleConfiguration><Rule><ID>expired-photos</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><DelMarkerExpiration><Days>1</Days></DelMarkerExpiration></Rule></LifecycleConfiguration>"#;

fn request_lifecycle_purge() -> ObjectOptions {
    ObjectOptions {
        delete_all_versions: true,
        expiration: crate::ExpirationOptions {
            expire: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

#[tokio::test]
async fn a_lifecycle_purge_checks_the_current_rule_before_removing_all_versions() {
    let (pools, disks) = purge_fixture(true);
    let retained = EXPIRE_ALL.replace("<Prefix></Prefix>", "<Prefix>keep/</Prefix>");
    set_lifecycle(&pools, BUCKET, &retained);
    let error = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, request_lifecycle_purge())
        .await
        .unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &crate::LifecycleError::LifecycleNotApplicable),
        "{error:#}"
    );
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));

    set_lifecycle(&pools, BUCKET, EXPIRE_ALL);
    let expired = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, request_lifecycle_purge())
        .await
        .unwrap();
    assert_eq!(expired.version_id, MARKER);
    assert!(expired.delete_marker);
    for disk in disks {
        assert_eq!(&*disk.deleted_versions.lock(), &[OLD, MARKER]);
    }
}

#[tokio::test]
async fn lifecycle_expiry_of_an_already_removed_key_completes_without_a_purge() {
    let (pools, disks) = purge_fixture(false);
    set_lifecycle(&pools, BUCKET, EXPIRE_ALL);
    let result = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
    let options = ObjectOptions {
        delete_all_result: Some(result.clone()),
        ..request_lifecycle_purge()
    };

    let removed = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap();

    assert_eq!(removed.name, OBJECT);
    let state = result.lock();
    assert!(state.complete);
    assert!(!state.started);
    assert_eq!(state.removed, 0);
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn lifecycle_expiry_does_not_touch_a_key_when_its_history_cannot_be_read() {
    let (pools, disks) = configured_purge_fixture(true, |index, drive| {
        if index < 2 {
            drive.raw_read_failure = Some((OBJECT.into(), StorageError::DiskAccessDenied));
        }
    });
    set_lifecycle(&pools, BUCKET, EXPIRE_ALL);

    let error = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, request_lifecycle_purge())
        .await
        .unwrap_err();

    assert!(crate::is_err_write_quorum(&error), "{error:#}");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn lifecycle_expiry_refuses_a_history_that_changes_between_approval_and_confirmation() {
    let (pools, disks) = purge_fixture(true);
    set_lifecycle(&pools, BUCKET, EXPIRE_ALL);
    for (index, disk) in disks.iter().enumerate() {
        let old_view = written_versions(index);
        let mut full_history = old_view.clone();
        let mut recovered = full_history[0].clone();
        recovered.version_id = "3a1b4809-ccf1-47e9-9ee8-79922ed666e2".into();
        recovered.mod_time = Timestamp::from_secs_nanos(1_699_900_000, 0);
        full_history.push(recovered);
        disk.seed_versions(BUCKET, OBJECT, full_history);
        *disk.initial_raw_versions.lock() = Some((OBJECT.into(), old_view));
    }

    let error = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, request_lifecycle_purge())
        .await
        .unwrap_err();

    assert!(crate::is_err_write_quorum(&error), "{error:#}");
    assert!(disks.iter().all(|disk| disk.initial_raw_versions.lock().is_none()));
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn a_purge_refuses_an_undecodable_minority_copy_even_with_a_readable_history() {
    let (pools, disks) = configured_purge_fixture(true, |index, drive| {
        if index == 0 {
            drive.corrupt_object_metadata.push((BUCKET.into(), OBJECT.into()));
        }
    });
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    let failure = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap_err();

    assert!(crate::is_err_write_quorum(&failure), "{failure:#}");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));
}

#[tokio::test]
async fn an_undecodable_history_queues_the_versions_seen_on_readable_drives_for_healing() {
    let (pools, disks) = configured_purge_fixture(true, |index, drive| {
        if index < 2 {
            drive.corrupt_object_metadata.push((BUCKET.into(), OBJECT.into()));
        }
    });
    let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
    let failure = pools
        .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_write_quorum(&failure), "{failure:#}");
    assert!(disks.iter().all(|disk| disk.deleted_versions.lock().is_empty()));

    let mrf = pools.deps.heal.mrf_state();
    let mut queued = mrf.op_ch_rx.lock().await;
    let ids: HashSet<_> = (0..2)
        .map(|_| {
            let operation = queued.try_recv().unwrap();
            assert_eq!((operation.bucket.as_str(), operation.object.as_str()), (BUCKET, OBJECT));
            operation.version_id
        })
        .collect();
    assert_eq!(ids, HashSet::from([OLD.into(), MARKER.into()]));
    assert!(queued.try_recv().is_err());
}

#[tokio::test]
async fn a_drive_missing_a_version_before_purge_counts_as_already_deleted() {
    for keep_marker in [false, true] {
        let (pools, disks) = configured_purge_fixture(false, |index, drive| {
            let mut history = written_versions(index);
            if index == 0 {
                history.remove(0);
                if !keep_marker {
                    history.clear();
                }
            }
            drive.seed_versions(BUCKET, OBJECT, history);
        });
        let options = batch_approval(MARKER, written_versions(0)[1].mod_time);
        pools
            .delete_object(&Ctx::background(), BUCKET, OBJECT, options)
            .await
            .unwrap();
        let expected: &[&str] = if keep_marker { &[MARKER] } else { &[] };
        assert_eq!(&*disks[0].deleted_versions.lock(), expected);
        assert!(
            disks[1..]
                .iter()
                .all(|disk| disk.deleted_versions.lock().as_slice() == [OLD, MARKER])
        );
    }
}
