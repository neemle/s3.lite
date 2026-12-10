use super::*;

#[tokio::test]
async fn a_queued_restore_expiry_keeps_a_copy_renewed_since_the_scan() {
    let mut renewed = restored_version();
    let new_deadline = Timestamp::now() + std::time::Duration::from_secs(7 * 86400);
    renewed.metadata.insert(
        xhttp::AMZ_RESTORE.into(),
        format!("ongoing-request=false, expiry-date=\"{}\"", new_deadline.to_http_date()),
    );
    let set = erasure_set_with_version(&renewed);
    lifecycle_policy::install(&set, Some(noncurrent_rule("report")));
    let mut options = expiry_options(&renewed.version_id);
    options.transition.expire_restored = true;

    let error = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<LifecycleError>(),
        Some(LifecycleError::LifecycleNotApplicable)
    ));
    let generation = set
        .read_restore_generation(&Ctx::background(), address(&renewed))
        .await
        .unwrap();
    assert!(!generation.split);
    assert_eq!(
        generation.fi.metadata[xhttp::AMZ_RESTORE],
        renewed.metadata[xhttp::AMZ_RESTORE]
    );
}

#[tokio::test]
async fn a_queued_restore_expiry_preserves_the_version_after_the_bucket_rule_is_removed() {
    let info = restored_version();
    let set = erasure_set_with_version(&info);
    lifecycle_policy::install(&set, None);
    let mut options = expiry_options(&info.version_id);
    options.transition.expire_restored = true;

    let error = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_version_not_found(&error), "{error:#}");
    let generation = set
        .read_restore_generation(&Ctx::background(), address(&info))
        .await
        .unwrap();
    assert_eq!(
        generation.fi.metadata[xhttp::AMZ_RESTORE],
        info.metadata[xhttp::AMZ_RESTORE]
    );
}

#[tokio::test]
async fn expiry_leaves_a_null_delete_marker_that_replaced_the_restored_version() {
    let mut marker = object_info();
    marker.version_id = NULL_VERSION_ID.into();
    marker.deleted = true;
    let set = erasure_set_with_version(&marker);
    lifecycle_policy::install(&set, Some(noncurrent_rule("report")));
    let mut options = expiry_options(NULL_VERSION_ID);
    options.versioned = false;
    options.version_suspended = true;
    options.transition.expire_restored = true;
    let error = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert!(is_err_version_not_found(&error), "{error:#}");

    let (kept, marker_error) = set
        .get_object_info_full(
            "reports",
            "report.csv",
            ObjectOptions {
                version_id: NULL_VERSION_ID.into(),
                version_suspended: true,
                ..Default::default()
            },
        )
        .await;
    assert!(is_err_method_not_allowed(&marker_error.unwrap()));
    assert!(kept.delete_marker);
    assert_eq!(kept.mod_time, marker.mod_time);
}

#[tokio::test]
async fn a_checked_lifecycle_expiry_refuses_a_legal_hold_added_since_the_pool_check() {
    let mut info = object_info();
    info.metadata.insert(legal_hold_key(), "ON".into());
    let set = erasure_set_with_version(&info);
    lifecycle_policy::install_with_lock(&set, Some(noncurrent_rule("report")), true);
    let mut options = expiry_options(&info.version_id);
    options.expiration.checked_all_pools = true;

    let error = set.delete_object("reports", "report.csv", options).await.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<LifecycleError>(),
        Some(LifecycleError::LifecycleNotApplicable)
    ));
    let retained = set
        .get_object_info(
            "reports",
            "report.csv",
            ObjectOptions {
                versioned: true,
                version_id: info.version_id,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(retained.user_defined[&legal_hold_key()], "ON");
}

#[tokio::test]
async fn lifecycle_expiry_requires_the_bucket_to_still_have_a_policy() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    lifecycle_policy::install(&set, None);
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
