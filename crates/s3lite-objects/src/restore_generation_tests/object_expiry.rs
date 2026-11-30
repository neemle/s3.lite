use crate::internal::bucket::lifecycle;
use s3lite_ports::ports::storage::StoragePath;
use s3lite_time::Timestamp;

use super::*;

fn expiry_options(version_id: &str) -> ObjectOptions {
    let mut options = ObjectOptions {
        versioned: true,
        version_id: version_id.into(),
        ..Default::default()
    };
    options.expiration.expire = true;
    options
}

fn noncurrent_rule(prefix: &str) -> lifecycle::Lifecycle {
    let xml = format!(
        concat!(
            "<LifecycleConfiguration><Rule><ID>expire-old-reports</ID><Status>Enabled</Status>",
            "<Filter><Prefix>{}</Prefix></Filter><NoncurrentVersionExpiration>",
            "<NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>"
        ),
        prefix,
    );
    lifecycle::parse_lifecycle_config(xml.as_bytes()).unwrap()
}

fn restored_version() -> FileInfo {
    let mut info = object_info();
    info.transition_status = lifecycle::TRANSITION_COMPLETE.into();
    info.transition_tier = "archive".into();
    info.transitioned_obj_name = "archive-key".into();
    info.transition_version_id = "remote-revision-1".into();
    info.metadata.insert(
        xhttp::AMZ_RESTORE.into(),
        "ongoing-request=false, expiry-date=\"Tue, 02 Jan 2024 03:04:05 GMT\"".into(),
    );
    info
}

pub(super) async fn set_with_history(latest: &FileInfo, older: &FileInfo) -> ErasureObjects {
    let mut disks = Vec::new();
    for position in 0..4 {
        let disk = drive_with(latest.clone(), position);
        let mut shard = older.clone();
        shard.erasure.index = shard.erasure.distribution[position];
        disk.write_metadata(
            &Ctx::background(),
            String::new(),
            StoragePath::new("reports", "report.csv"),
            shard,
        )
        .await
        .unwrap();
        disks.push(Some(disk as Arc<dyn StorageAPI>));
    }
    erasure_set(disks)
}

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
