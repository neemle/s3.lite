use super::*;

#[tokio::test]
async fn a_force_prefix_delete_removes_the_history_of_the_target() {
    let latest = object_info();
    let mut older = latest.clone();
    older.version_id = "9e998892-ac66-4bc1-bae8-b2ef57a52ca1".into();
    older.mod_time = latest.mod_time - std::time::Duration::from_secs(86400);
    let set = set_with_history(&latest, &older).await;
    let options = ObjectOptions {
        delete_prefix: true,
        ..Default::default()
    };
    set.delete_object("reports", "report.csv", options).await.unwrap();
    for version in [latest, older] {
        let result = set
            .get_object_info(
                "reports",
                "report.csv",
                ObjectOptions {
                    version_id: version.version_id,
                    versioned: true,
                    ..Default::default()
                },
            )
            .await;
        assert!(is_err_version_not_found(&result.unwrap_err()));
    }
}

#[tokio::test]
async fn noncurrent_expiry_checks_the_rule_and_only_removes_the_requested_version() {
    let latest = object_info();
    let mut older = latest.clone();
    older.version_id = "9e998892-ac66-4bc1-bae8-b2ef57a52ca1".into();
    older.mod_time = latest.mod_time - std::time::Duration::from_secs(86400);
    let set = set_with_history(&latest, &older).await;
    lifecycle_policy::install(&set, Some(noncurrent_rule("report")));

    let expired = set
        .delete_object("reports", "report.csv", expiry_options(&older.version_id))
        .await
        .unwrap();
    assert_eq!(expired.version_id, older.version_id);
    let remaining = set
        .get_object_info("reports", "report.csv", ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(remaining.version_id, latest.version_id);
    let result = set
        .get_object_info(
            "reports",
            "report.csv",
            ObjectOptions {
                version_id: older.version_id,
                ..Default::default()
            },
        )
        .await;
    assert!(is_err_version_not_found(&result.unwrap_err()));
}

#[tokio::test]
async fn a_queued_expiry_keeps_the_version_when_the_bucket_rule_changes() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    lifecycle_policy::install(&set, Some(noncurrent_rule("private/")));
    let error = set
        .delete_object("reports", "report.csv", expiry_options(&info.version_id))
        .await
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<LifecycleError>(),
        Some(LifecycleError::LifecycleNotApplicable)
    ));
    let current = set
        .get_object_info("reports", "report.csv", ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(current.version_id, info.version_id);
}

#[tokio::test]
async fn an_approved_expiry_preserves_the_surviving_shard_when_the_read_quorum_is_lost() {
    let info = object_info();
    let drive = drive_with(info.clone(), 0);
    let set = erasure_set(vec![Some(drive.clone()), None, None, None]);
    lifecycle_policy::install(&set, Some(noncurrent_rule("report")));

    let mut options = expiry_options(&info.version_id);
    options.expiration.checked_all_pools = true;
    let error = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "{error:#}"
    );
    let raw = drive
        .read_xl(&Ctx::background(), "reports".into(), "report.csv".into(), false)
        .await
        .unwrap();
    let mut metadata = XlMetaV2::default();
    metadata.load(&raw.buf.unwrap()).unwrap();
    assert_eq!(metadata.versions.len(), 1);
}

#[tokio::test]
async fn expiry_removes_the_local_restore_status_and_keeps_the_remote_version() {
    let info = restored_version();
    let set = erasure_set_with_version(&info);
    lifecycle_policy::install(&set, Some(noncurrent_rule("report")));
    let mut options = expiry_options(&info.version_id);
    options.transition.expire_restored = true;
    set.delete_object("reports", "report.csv", options).await.unwrap();

    let retained = set
        .get_object_info(
            "reports",
            "report.csv",
            ObjectOptions {
                versioned: true,
                version_id: info.version_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(retained.version_id, info.version_id);
    assert_eq!(retained.transitioned_object.name, info.transitioned_obj_name);
    assert_eq!(retained.transitioned_object.version_id, info.transition_version_id);
    assert!(retained.restore_expires.is_zero());
    assert!(retained.is_remote());
}

#[tokio::test]
async fn expiry_refuses_a_restored_copy_whose_deadline_was_renewed_on_some_drives() {
    let expired = restored_version();
    let mut renewed = expired.clone();
    renewed.metadata.insert(
        xhttp::AMZ_RESTORE.into(),
        "ongoing-request=false, expiry-date=\"Tue, 02 Jan 2035 03:04:05 GMT\"".into(),
    );
    let set = erasure_set(vec![
        Some(drive_with(expired.clone(), 0)),
        Some(drive_with(renewed.clone(), 1)),
        Some(drive_with(expired.clone(), 2)),
        Some(drive_with(renewed, 3)),
    ]);
    lifecycle_policy::install(&set, Some(noncurrent_rule("report")));
    let mut options = expiry_options(&expired.version_id);
    options.transition.expire_restored = true;

    let error = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<LifecycleError>(),
        Some(LifecycleError::LifecycleNotApplicable)
    ));
    let generation = set
        .read_restore_generation(&Ctx::background(), address(&expired))
        .await
        .unwrap();
    assert!(generation.split);
    assert_eq!(
        generation
            .drives
            .iter()
            .filter(|file| file.metadata.contains_key(xhttp::AMZ_RESTORE))
            .count(),
        4
    );
}
