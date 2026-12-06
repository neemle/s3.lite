use super::*;
use crate::internal::bucket::replication;
use s3lite_types::reloc::replication::{ReplicateDecision, ReplicateTargetDecision};
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};

fn delete_request(version_id: &str) -> ObjectToDelete {
    ObjectToDelete {
        object_v: ObjectV {
            object_name: "report.csv".into(),
            version_id: version_id.into(),
        },
        ..Default::default()
    }
}

#[tokio::test]
async fn a_purge_retry_requires_a_write_quorum_to_confirm_the_version_is_already_absent() {
    let ctx = Ctx::background();
    let info = object_info();
    let version = address(&info);
    let absent = erasure_set((0..4).map(|_| missing_version()).collect());
    let (all_absent, error) = absent.confirm_version_absent(&ctx, version.bucket, version.object, version.version_id).await;
    assert!(all_absent);
    assert!(error.is_none());

    let survivor = drive_with(info.clone(), 0);
    let minority = erasure_set(vec![
        Some(survivor.clone()),
        missing_version(),
        missing_version(),
        missing_version(),
    ]);
    let (all_absent, error) = minority.confirm_version_absent(&ctx, version.bucket, version.object, version.version_id).await;
    assert!(!all_absent);
    assert!(error.is_none());
    minority.check_purge_absent(&ctx, version.bucket, version.object, version.version_id).await.unwrap();
    assert!(survivor.read_xl(&ctx, version.bucket.into(), version.object.into(), false).await.is_ok());

    let no_write_quorum = erasure_set(vec![
        Some(survivor.clone()),
        missing_version(),
        missing_version(),
        None,
    ]);
    let error = no_write_quorum.check_purge_absent(&ctx, version.bucket, version.object, version.version_id)
        .await.unwrap_err();
    assert!(is_err_write_quorum(&error), "{error:#}");
    assert!(survivor.read_xl(&ctx, version.bucket.into(), version.object.into(), false).await.is_ok());
}

#[tokio::test]
async fn bulk_delete_removes_named_versions_before_adding_the_latest_delete_marker() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let requests = vec![delete_request(""), delete_request(&info.version_id)];
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let (deleted, errors) = set.delete_objects("reports", &requests, options.clone()).await;
    assert!(errors.iter().all(Option::is_none));
    assert_eq!(deleted.len(), 2);
    assert!(deleted[0].delete_marker && deleted[0].found);
    assert!(deleted[1].found);
    assert_eq!(deleted[1].version_id, info.version_id);

    let (latest, error) = set.get_object_info_full("reports", "report.csv", options.clone()).await;
    assert!(latest.delete_marker);
    assert_eq!(latest.version_id, deleted[0].delete_marker_version_id);
    assert!(is_err_object_not_found(&error.unwrap()));
    let specific = ObjectOptions {
        version_id: info.version_id,
        ..options
    };
    let error = set
        .get_object_info("reports", "report.csv", specific)
        .await
        .unwrap_err();
    assert!(is_err_version_not_found(&error));
}

#[tokio::test]
async fn a_bulk_delete_retry_succeeds_when_some_drives_already_removed_the_version() {
    let info = object_info();
    let set = erasure_set(vec![
        missing_version(),
        Some(drive_with(info.clone(), 1)),
        missing_version(),
        Some(drive_with(info.clone(), 3)),
    ]);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let before = set.get_object_info("reports", "report.csv", options.clone()).await.unwrap();
    assert_eq!(before.version_id, info.version_id);

    let (deleted, errors) = set
        .delete_objects("reports", &vec![delete_request(&info.version_id)], options.clone())
        .await;
    assert_eq!(errors.len(), 1);
    assert!(errors[0].is_none(), "{:?}", errors[0]);
    assert_eq!(deleted[0].version_id, info.version_id);
    assert!(!deleted[0].delete_marker);
    let error = set.get_object_info("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_version_not_found(&error), "{error:?}");
}

#[tokio::test]
async fn a_versioned_delete_hides_the_object_but_keeps_its_named_version() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let removed = set
        .delete_object("reports", "report.csv", options.clone())
        .await
        .unwrap();
    assert!(removed.delete_marker);
    assert_ne!(removed.version_id, info.version_id);

    let stored = set
        .get_object_info(
            "reports",
            "report.csv",
            ObjectOptions {
                version_id: info.version_id.clone(),
                ..options.clone()
            },
        )
        .await
        .unwrap();
    assert_eq!(stored.version_id, info.version_id);
    assert_eq!(stored.size, info.size);
    let (latest, error) = set.get_object_info_full("reports", "report.csv", options).await;
    assert!(is_err_object_not_found(&error.unwrap()));
    assert_eq!(latest.version_id, removed.version_id);
}

#[tokio::test]
async fn a_retention_denial_keeps_the_named_version_readable() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let mut options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let expected_version = info.version_id.clone();
    options.set_eval_retention_bypass_fn(Arc::new(move |stored, lookup_error| {
        assert!(lookup_error.is_none());
        assert_eq!(stored.version_id, expected_version);
        Box::pin(async move {
            Err(ObjectLocked {
                bucket: stored.bucket,
                object: stored.name,
                version_id: stored.version_id,
                ..Default::default()
            }
            .into())
        })
    }));

    let error = set.delete_object("reports", "report.csv", options.clone()).await.unwrap_err();
    let denied = error.downcast_ref::<ObjectLocked>().unwrap();
    assert_eq!(denied.version_id, info.version_id);
    let stored = set.get_object_info("reports", "report.csv", options).await.unwrap();
    assert_eq!(stored.version_id, info.version_id);
    assert_eq!(stored.size, info.size);
}

#[tokio::test]
async fn a_suspended_delete_checks_retention_on_the_null_version_even_when_a_named_version_is_latest() {
    let latest = object_info();
    let mut null = latest.clone();
    null.version_id = NULL_VERSION_ID.to_owned();
    null.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_699_999_999, 0);
    let disks = (0..4)
        .map(|position| {
            let mut metadata = XlMetaV2::default();
            for mut info in [latest.clone(), null.clone()] {
                info.erasure.index = info.erasure.distribution[position];
                metadata.add_version(info).unwrap();
            }
            let drive: Arc<dyn StorageAPI> = Arc::new(drive::MetadataDrive::new(Ok(
                metadata.append_to(Vec::new()).unwrap(),
            )));
            Some(drive)
        })
        .collect();
    let set = erasure_set(disks);
    let mut options = ObjectOptions {
        version_suspended: true,
        refuse_locked_overwrite: true,
        ..Default::default()
    };
    let current = set.get_object_info("reports", "report.csv", options.clone()).await.unwrap();
    assert_eq!(current.version_id, latest.version_id);
    options.set_eval_retention_bypass_fn(Arc::new(|stored, lookup_error| {
        assert!(lookup_error.is_none());
        assert_eq!(stored.version_id, NULL_VERSION_ID);
        Box::pin(async move {
            Err(ObjectLocked {
                bucket: stored.bucket,
                object: stored.name,
                version_id: stored.version_id,
                ..Default::default()
            }
            .into())
        })
    }));

    let error = set.delete_object("reports", "report.csv", options.clone()).await.unwrap_err();
    assert_eq!(error.downcast_ref::<ObjectLocked>().unwrap().version_id, NULL_VERSION_ID);
    options.version_id = NULL_VERSION_ID.to_owned();
    let stored = set.get_object_info("reports", "report.csv", options).await.unwrap();
    assert_eq!(stored.mod_time, null.mod_time);
    assert!(!stored.delete_marker);
}

#[tokio::test]
async fn deleting_a_named_version_without_read_quorum_preserves_its_surviving_metadata() {
    let info = object_info();
    let surviving_drive = drive_with(info.clone(), 0);
    let degraded_set = erasure_set(vec![Some(surviving_drive.clone()), None, None, None]);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };

    let error = degraded_set
        .delete_object("reports", "report.csv", options.clone())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some());

    let recovered_set = erasure_set(vec![
        Some(surviving_drive),
        Some(drive_with(info.clone(), 1)),
        None,
        None,
    ]);
    let stored = recovered_set.get_object_info("reports", "report.csv", options).await.unwrap();
    assert_eq!(stored.version_id, info.version_id);
    assert_eq!(stored.size, info.size);
}

#[tokio::test]
async fn an_erasure_set_cannot_apply_a_pool_wide_version_purge() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let options = ObjectOptions {
        delete_all_versions: true,
        ..Default::default()
    };
    let error = set
        .delete_object("reports", "report.csv", options.clone())
        .await
        .unwrap_err();
    assert!(error.downcast_ref::<NotImplemented>().is_some());
    let requests = vec![delete_request("")];
    let (_, mut errors) = set.delete_objects("reports", &requests, options).await;
    assert!(
        errors
            .pop()
            .flatten()
            .unwrap()
            .downcast_ref::<NotImplemented>()
            .is_some()
    );

    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let stored = set.get_object_info("reports", "report.csv", options).await.unwrap();
    assert_eq!(stored.version_id, info.version_id);
}

#[tokio::test]
async fn a_delete_metadata_callback_records_the_selected_replication_target() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let arn = "arn:s3lite:replication::1fa23619-0e84-4cd0-88d2-0479b1554e3f:reports";
    let mut expected = ReplicateDecision::default();
    expected.set(ReplicateTargetDecision {
        arn: arn.into(),
        replicate: true,
        ..Default::default()
    });
    let decision = expected.clone();
    let version = info.version_id.clone();
    let options = ObjectOptions {
        versioned: true,
        eval_metadata_fn: Some(Arc::new(move |stored, error| {
            let decision = decision.clone();
            assert_eq!(stored.version_id, version);
            assert!(error.is_none());
            Box::pin(async move { (stored, decision, None) })
        })),
        ..Default::default()
    };
    let deleted = set.delete_object("reports", "report.csv", options).await.unwrap();
    assert!(deleted.delete_marker);
    assert_eq!(deleted.replication_decision, expected.string());
    let (marker, error) = set
        .get_object_info_full(
            "reports",
            "report.csv",
            ObjectOptions {
                versioned: true,
                ..Default::default()
            },
        )
        .await;
    assert!(is_err_object_not_found(&error.unwrap()));
    assert_eq!(marker.replication_status, *replication::PENDING);
    assert!(marker.replication_status_internal.contains(arn));
    assert_eq!(marker.version_id, deleted.version_id);
}

#[tokio::test]
async fn a_metadata_callback_can_refuse_a_delete_before_it_replaces_the_version() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let version = info.version_id.clone();
    let options = ObjectOptions {
        versioned: true,
        version_id: version.clone(),
        eval_metadata_fn: Some(Arc::new(move |stored, error| {
            assert_eq!(stored.version_id, version);
            assert!(error.is_none());
            Box::pin(async move {
                let error = PreConditionFailed {};
                (stored, ReplicateDecision::default(), Some(error.into()))
            })
        })),
        ..Default::default()
    };

    let error = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert!(error.downcast_ref::<PreConditionFailed>().is_some(), "{error:#}");
    let stored = set
        .get_object_info("reports", "report.csv", ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(stored.version_id, info.version_id);
    assert_eq!(stored.mod_time, info.mod_time);
}

#[tokio::test]
async fn a_prefix_delete_reports_a_missing_bucket_from_the_storage_set() {
    use crate::erasure_object::local_drive_tests::DriveDirectory;

    let (directories, disks): (Vec<_>, Vec<_>) = (0..4)
        .map(|_| {
            let (directory, disk) = DriveDirectory::create("reports");
            (directory, Some(disk))
        })
        .unzip();
    let set = erasure_set(disks);
    let options = ObjectOptions {
        delete_prefix: true,
        ..Default::default()
    };
    let error = set
        .delete_object("absent-reports", "monthly/", options)
        .await
        .unwrap_err();
    assert!(is_err_bucket_not_found(&error), "{error:#}");
    assert!(directories.iter().all(|directory| directory.0.join("reports").is_dir()));
}

#[tokio::test]
async fn a_replica_deletion_inserts_its_marker_when_the_version_is_missing() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let mut options = ObjectOptions {
        version_id: object_info().version_id,
        versioned: true,
        delete_marker: true,
        replication_request: true,
        refuse_locked_overwrite: true,
        ..Default::default()
    };
    options.set_replica_status(replication::REPLICA.clone());
    let replicated = set
        .delete_object("reports", "report.csv", options.clone())
        .await
        .unwrap();
    assert!(replicated.delete_marker);
    assert_eq!(replicated.version_id, options.version_id);
    let (stored, error) = set
        .get_object_info_full(
            "reports",
            "report.csv",
            ObjectOptions {
                versioned: true,
                ..Default::default()
            },
        )
        .await;
    assert!(is_err_object_not_found(&error.unwrap()));
    assert_eq!(stored.replication_status, *replication::REPLICA);
    assert_eq!(stored.version_id, replicated.version_id);
}

#[tokio::test]
async fn a_replica_marker_cannot_replace_the_version_held_on_the_receiving_site() {
    let mut info = object_info();
    info.metadata.insert(legal_hold_key(), "ON".into());
    let set = erasure_set_with_version(&info);
    let mut options = ObjectOptions {
        version_id: info.version_id.clone(),
        versioned: true,
        delete_marker: true,
        replication_request: true,
        refuse_locked_overwrite: true,
        ..Default::default()
    };
    options.set_replica_status(replication::REPLICA.clone());
    let error = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<ObjectLocked>().unwrap().version_id,
        info.version_id
    );
    let kept = set
        .get_object_info(
            "reports",
            "report.csv",
            ObjectOptions {
                versioned: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(kept.version_id, info.version_id);
    assert_eq!(kept.user_defined[&legal_hold_key()], "ON");
}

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

fn drive_holding_a_stored_marker(info: FileInfo) -> Arc<dyn StorageAPI> {
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info).unwrap();
    Arc::new(drive::MetadataDrive::new(Ok(metadata.append_to(Vec::new()).unwrap())))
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