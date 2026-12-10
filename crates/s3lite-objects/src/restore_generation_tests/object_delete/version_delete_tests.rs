use super::*;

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
