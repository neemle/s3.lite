use super::*;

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
