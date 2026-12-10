use super::*;

#[tokio::test]
async fn a_named_marker_purge_accepts_drives_that_already_removed_the_marker() {
    let mut marker = object_info();
    marker.deleted = true;
    let set = erasure_set(vec![
        Some(drive_with(marker.clone(), 0)),
        Some(drive_with(marker.clone(), 1)),
        missing_version(),
        missing_version(),
    ]);
    let options = ObjectOptions {
        version_id: marker.version_id,
        versioned: true,
        ..Default::default()
    };
    let before = set.get_object_info_full("reports", "report.csv", options.clone()).await;
    assert!(before.0.delete_marker);
    assert!(is_err_method_not_allowed(&before.1.unwrap()));

    let purged = set
        .delete_object("reports", "report.csv", options.clone())
        .await
        .unwrap();
    assert!(purged.delete_marker);
    assert_eq!(purged.version_id, options.version_id);
    let absent = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_version_not_found(&absent), "{absent:#}");
}

#[tokio::test]
async fn removing_a_named_null_marker_in_a_suspended_bucket_reports_the_removed_marker() {
    let mut marker = object_info();
    marker.version_id = NULL_VERSION_ID.into();
    marker.deleted = true;
    marker.size = 0;
    marker.parts.clear();
    marker.erasure = Default::default(); // a stored delete marker carries no erasure layout
    let set = erasure_set((0..4).map(|_| Some(drive_holding_a_stored_marker(marker.clone()))).collect());
    let options = ObjectOptions {
        version_suspended: true,
        version_id: NULL_VERSION_ID.into(),
        ..Default::default()
    };

    let removed = set
        .delete_object("reports", "report.csv", options.clone())
        .await
        .unwrap();
    assert_eq!(removed.version_id, NULL_VERSION_ID);
    assert!(removed.delete_marker, "the version that was removed is a delete marker");
    let absent = set.get_object_info("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_version_not_found(&absent), "{absent:#}");
}

#[tokio::test]
async fn a_replicating_purge_keeps_the_named_version_until_the_target_confirms_removal() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let arn = "arn:s3lite:replication::1fa23619-0e84-4cd0-88d2-0479b1554e3f:reports";
    let mut decision = ReplicateDecision::default();
    decision.set(ReplicateTargetDecision { arn: arn.into(), replicate: true, ..Default::default() });
    let version = ObjectOptions { versioned: true, version_id: info.version_id.clone(), ..Default::default() };
    let pending = ObjectOptions {
        eval_metadata_fn: Some(Arc::new(move |stored, error| {
            assert!(error.is_none());
            let decision = decision.clone();
            Box::pin(async move { (stored, decision, None) })
        })),
        ..version.clone()
    };
    let marked = set.delete_object("reports", "report.csv", pending).await.unwrap();
    assert_eq!(marked.version_id, info.version_id);
    let (hidden, _, error) = set.get_object_info_and_quorum("reports", "report.csv", &version).await;
    assert!(is_err_method_not_allowed(&error.unwrap()));
    assert_eq!(hidden.version_purge_status, *replication::VERSION_PURGE_PENDING);
    assert_eq!(hidden.version_id, info.version_id);

    let mut complete = version.clone();
    complete.delete_replication.version_purge_status_internal = replication::VERSION_PURGE_COMPLETE.to_string();
    let purged = set.delete_object("reports", "report.csv", complete).await.unwrap();
    assert_eq!(purged.version_id, info.version_id);
    assert!(!purged.delete_marker);
    let absent = set.get_object_info("reports", "report.csv", version).await.unwrap_err();
    assert!(is_err_version_not_found(&absent), "{absent:#}");
}

#[tokio::test]
async fn a_suspended_delete_cannot_replace_an_older_null_version_under_hold() {
    let latest = object_info();
    let mut null = latest.clone();
    null.version_id = NULL_VERSION_ID.into();
    null.mod_time = latest.mod_time - std::time::Duration::from_secs(300);
    null.metadata.insert(legal_hold_key(), "ON".into());
    let set = object_expiry::set_with_history(&latest, &null).await;
    let options = ObjectOptions {
        version_suspended: true,
        refuse_locked_overwrite: true,
        ..Default::default()
    };
    let error = set.delete_object("reports", "report.csv", options.clone()).await.unwrap_err();
    let protected = error.downcast_ref::<ObjectLocked>().expect("held null version");
    assert_eq!(protected.version_id, NULL_VERSION_ID);
    let visible = set.get_object_info("reports", "report.csv", options.clone()).await.unwrap();
    assert_eq!(visible.version_id, latest.version_id);
    let older = ObjectOptions { version_id: NULL_VERSION_ID.into(), ..options };
    let stored = set.get_object_info("reports", "report.csv", older).await.unwrap();
    assert_eq!(stored.user_defined[&legal_hold_key()], "ON");
    assert_eq!(stored.mod_time, null.mod_time);
}

#[tokio::test]
async fn an_unversioned_delete_can_use_write_quorum_after_temporary_metadata_read_failures() {
    let mut info = object_info();
    info.version_id.clear();
    let drives: Vec<_> = (0..4).map(|index| drive_with(info.clone(), index)).collect();
    let set = erasure_set(drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect());
    for drive in &drives[..3] {
        drive.fail_next_metadata_read();
    }
    let options = ObjectOptions::default();
    let deleted = set.delete_object("reports", "report.csv", options.clone()).await.unwrap();
    assert!(!deleted.delete_marker);
    assert!(deleted.version_id.is_empty());

    let error = set.get_object_info("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
}

#[tokio::test]
async fn an_unversioned_delete_without_enough_online_drives_preserves_the_existing_copy() {
    let mut info = object_info();
    info.version_id.clear();
    let survivor = drive_with(info.clone(), 0);
    let set = erasure_set(vec![Some(survivor.clone()), None, None, None]);
    let options = ObjectOptions::default();
    let error = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_write_quorum(&error), "{error:#}");

    let raw = survivor.read_xl(&Ctx::background(), "reports".into(), "report.csv".into(), false).await.unwrap();
    let version = get_file_info(raw.buf.as_deref().unwrap(), "reports", "report.csv", NULL_VERSION_ID, FileInfoOpts::default()).unwrap();
    assert_eq!(version.mod_time, info.mod_time);
}

#[tokio::test]
async fn a_purge_of_a_versionless_object_is_proved_by_drives_answering_a_missing_object() {
    let ctx = Ctx::background();
    let absent = erasure_set((0..4).map(|_| missing_version()).collect());

    let (all_absent, error) = absent.confirm_version_absent(&ctx, "reports", "report.csv", "").await;

    assert!(all_absent, "every drive says the object is not there");
    assert!(error.is_none(), "{error:?}");
}

#[tokio::test]
async fn a_delete_that_keeps_the_audit_log_quiet_still_removes_the_object() {
    let mut info = object_info();
    info.version_id.clear();
    let set = erasure_set_with_version(&info);

    set.delete_object("reports", "report.csv", ObjectOptions { no_audit_log: true, ..Default::default() })
        .await
        .unwrap();
    let error = set
        .get_object_info("reports", "report.csv", ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
}

#[tokio::test]
async fn a_delete_that_no_drive_will_record_reports_the_failure_and_keeps_the_object() {
    let mut info = object_info();
    info.version_id.clear();
    let drives: Vec<_> = (0..4).map(|index| drive_with(info.clone(), index)).collect();
    let set = erasure_set(drives.iter().map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>)).collect());
    for drive in &drives {
        drive.refuse_writes(StorageError::FaultyDisk);
    }

    let error = set.delete_object("reports", "report.csv", ObjectOptions::default()).await.unwrap_err();
    assert!(!is_err_object_not_found(&error), "the drives refused the removal, they did not report an absent object: {error:#}");

    let stored = set.get_object_info("reports", "report.csv", ObjectOptions::default()).await.unwrap();
    assert_eq!(stored.mod_time, info.mod_time, "the refused delete leaves the stored copy alone");
}
