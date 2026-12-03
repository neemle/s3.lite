use std::sync::atomic::{AtomicUsize, Ordering};

use s3lite_ports::ports::storage::{StoragePath, VersionLoc};
use s3lite_types::reloc::xl_consts::ReadOptions;

use super::*;

#[tokio::test]
async fn retaining_the_latest_version_evaluates_its_metadata_once_and_persists_the_headers() {
    let mut info = object_info();
    info.metadata.insert("content-type".into(), "text/csv".into());
    let set = erasure_set_with_version(&info);
    let eval_calls = Arc::new(AtomicUsize::new(0));
    let calls = eval_calls.clone();
    let queried_version = info.version_id.clone();
    let retention = "2030-01-01T00:00:00Z";
    let options = ObjectOptions {
        versioned: true,
        m_time: info.mod_time,
        eval_metadata_fn: Some(Arc::new(move |mut current, error| {
            assert!(error.is_none());
            assert_eq!(current.version_id, queried_version);
            assert_eq!(current.content_type, "text/csv");
            calls.fetch_add(1, Ordering::Relaxed);
            current
                .user_defined
                .insert(xhttp::AMZ_OBJECT_LOCK_MODE.to_ascii_lowercase(), "GOVERNANCE".into());
            current.user_defined.insert(
                xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_ascii_lowercase(),
                retention.into(),
            );
            Box::pin(async move { (current, Default::default(), None) })
        })),
        ..Default::default()
    };
    let version = address(&info);
    let updated = set
        .put_object_metadata(version.bucket, version.object, options)
        .await
        .unwrap();
    assert_eq!(updated.version_id, info.version_id);
    assert_eq!(updated.mod_time, info.mod_time);
    assert_eq!(eval_calls.load(Ordering::Relaxed), 1);

    let reread = set
        .get_object_info(
            version.bucket,
            version.object,
            ObjectOptions {
                versioned: true,
                version_id: info.version_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(reread.content_type, "text/csv");
    assert_eq!(
        reread.user_defined[&xhttp::AMZ_OBJECT_LOCK_MODE.to_ascii_lowercase()],
        "GOVERNANCE"
    );
    assert_eq!(
        reread.user_defined[&xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_ascii_lowercase()],
        retention
    );
}

#[tokio::test]
async fn a_retention_evaluator_can_refuse_an_update_without_persisting_its_changes() {
    let mut info = object_info();
    let until = xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_ascii_lowercase();
    let original = "2030-01-01T00:00:00Z";
    info.metadata.insert(until.clone(), original.into());
    let set = erasure_set_with_version(&info);
    let version = address(&info);
    let key = until.clone();
    let requested = ObjectOptions {
        version_id: info.version_id.clone(),
        m_time: info.mod_time,
        eval_metadata_fn: Some(Arc::new(move |mut current, _| {
            let refusal = ObjectLocked {
                bucket: current.bucket.clone(),
                object: current.name.clone(),
                version_id: current.version_id.clone(),
                ..Default::default()
            };
            current.user_defined.insert(key.clone(), "2029-01-01T00:00:00Z".into());
            Box::pin(async move { (current, Default::default(), Some(refusal.into())) })
        })),
        ..Default::default()
    };
    let error = set
        .put_object_metadata(version.bucket, version.object, requested)
        .await
        .unwrap_err();
    let refusal = error.downcast_ref::<ObjectLocked>().unwrap();
    assert_eq!(refusal.version_id, version.version_id);
    let actual = set
        .get_object_info(
            version.bucket,
            version.object,
            ObjectOptions {
                version_id: info.version_id.clone(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(actual.user_defined[&until], original);
}

#[tokio::test]
async fn metadata_updates_refuse_a_delete_marker_with_its_version_intact() {
    let mut info = object_info();
    info.deleted = true;
    let set = erasure_set_with_version(&info);
    let version = address(&info);
    let error = set
        .put_object_metadata(
            version.bucket,
            version.object,
            ObjectOptions {
                version_id: info.version_id.clone(),
                versioned: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(is_err_method_not_allowed(&error), "{error:#}");
    let (marker, error) = set
        .get_object_info_full(version.bucket, version.object, ObjectOptions::default())
        .await;
    assert!(marker.delete_marker);
    assert_eq!(marker.version_id, version.version_id);
    assert!(is_err_object_not_found(&error.unwrap()));
}

#[tokio::test]
async fn metadata_and_tag_updates_report_write_quorum_loss_after_reading_the_version() {
    let mut info = object_info();
    info.metadata.insert("content-type".into(), "text/csv".into());
    let first = drive_with(info.clone(), 0);
    let second = drive_with(info.clone(), 1);
    let third = drive_with(info.clone(), 2);
    let set = erasure_set(vec![Some(first.clone()), Some(second), Some(third), None]);
    let version = address(&info);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        m_time: info.mod_time,
        ..Default::default()
    };

    first.fail_next_write();
    let error = set
        .put_object_metadata(version.bucket, version.object, options.clone())
        .await
        .unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "{error:#}"
    );

    first.fail_next_write();
    let error = set
        .put_object_tags(version.bucket, version.object, "readiness=approved", options)
        .await
        .unwrap_err();
    assert!(
        s3lite_errkit::find::<_, InsufficientWriteQuorum>(&error).is_some(),
        "{error:#}"
    );

    let stored = first
        .read_version(
            &Ctx::background(),
            VersionLoc {
                path: StoragePath::new(version.bucket, version.object),
                version_id: version.version_id.into(),
                ..Default::default()
            },
            ReadOptions::default(),
        )
        .await
        .unwrap();
    assert!(!stored.metadata.contains_key(xhttp::AMZ_OBJECT_TAGGING));
}

#[tokio::test]
async fn decommissioning_a_transitioned_version_keeps_its_tier_reference_and_uses_the_destination_layout() {
    let mut info = object_info();
    info.transition_status = internal::bucket::lifecycle::TRANSITION_COMPLETE.into();
    info.transition_tier = "archive".into();
    info.transitioned_obj_name = "archive/catalog/part-1".into();
    info.transition_version_id = "remote-version-1".into();
    let disks: Vec<_> = (0..6)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(
        disks
            .iter()
            .map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    let version = address(&info);
    set.decom_tiered_object(
        version.bucket,
        version.object,
        info.clone(),
        ObjectOptions {
            data_movement: true,
            versioned: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let mut positions = Vec::new();
    for disk in disks {
        let stored = disk
            .read_version(
                &Ctx::background(),
                VersionLoc {
                    path: StoragePath::new(version.bucket, version.object),
                    version_id: version.version_id.into(),
                    ..Default::default()
                },
                ReadOptions::default(),
            )
            .await
            .unwrap();
        assert_eq!(stored.erasure.data_blocks, 4);
        assert_eq!(stored.erasure.parity_blocks, 2);
        assert_eq!(stored.transition_tier, info.transition_tier);
        assert_eq!(stored.transitioned_obj_name, info.transitioned_obj_name);
        assert_eq!(stored.transition_version_id, info.transition_version_id);
        assert_eq!(stored.mod_time, info.mod_time);
        positions.push(stored.erasure.index);
    }
    positions.sort_unstable();
    assert_eq!(positions, [1, 2, 3, 4, 5, 6]);
}

#[tokio::test]
async fn decommissioning_into_a_set_with_as_many_parity_as_data_drives_asks_for_one_copy_more() {
    let info = object_info();
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect());
    let version = address(&info);
    let move_options = ObjectOptions { data_movement: true, ..Default::default() };

    // Two data and two parity drives: the set asks for one copy more than the data
    // drives, so two refusals leave it short.
    drives[0].fail_next_write();
    drives[1].fail_next_write();
    let error = set
        .decom_tiered_object(version.bucket, version.object, info.clone(), move_options.clone())
        .await
        .unwrap_err();
    assert!(is_err_write_quorum(&error), "{error:#}");

    // One refusal still leaves the three copies the set requires.
    drives[0].fail_next_write();
    set.decom_tiered_object(version.bucket, version.object, info.clone(), move_options)
        .await
        .unwrap();
    let stored = drives[3]
        .read_version(
            &Ctx::background(),
            VersionLoc {
                path: StoragePath::new(version.bucket, version.object),
                version_id: version.version_id.into(),
                ..Default::default()
            },
            ReadOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(stored.erasure.data_blocks, 2);
    assert_eq!(stored.erasure.parity_blocks, 2);
}

#[tokio::test]
async fn an_update_that_carries_no_metadata_writes_nothing_to_the_drives() {
    let mut stored = object_info();
    stored.metadata.insert("content-type".into(), "text/csv".into());
    let disk = drive_with(stored.clone(), 0);
    let set = erasure_set(vec![Some(disk.clone() as Arc<dyn StorageAPI>), None, None, None]);
    let version = address(&stored);

    set.update_object_meta(
        version.bucket,
        version.object,
        &FileInfo { name: stored.name.clone(), ..Default::default() },
        &set.get_disks(),
    )
    .await
    .unwrap();

    let kept = disk
        .read_version(
            &Ctx::background(),
            VersionLoc {
                path: StoragePath::new(version.bucket, version.object),
                version_id: version.version_id.into(),
                ..Default::default()
            },
            ReadOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(kept.metadata, stored.metadata, "an update with no metadata leaves the version as it was");
}

#[tokio::test]
async fn a_tag_update_of_an_unversioned_object_in_a_suspended_bucket_names_the_null_version() {
    let mut info = object_info();
    info.version_id.clear();
    info.metadata.insert("content-type".into(), "text/csv".into());
    let set = erasure_set_with_version(&info);

    let tagged = set
        .put_object_tags(
            "reports",
            "report.csv",
            "readiness=approved",
            ObjectOptions { version_suspended: true, ..Default::default() },
        )
        .await
        .unwrap();
    assert_eq!(tagged.version_id, NULL_VERSION_ID, "a suspended bucket names the null version");
    assert_eq!(tagged.user_tags, "readiness=approved");
    let stored = set
        .get_object_info("reports", "report.csv", ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(stored.user_tags, "readiness=approved");
}

#[tokio::test]
async fn decommissioning_a_tiered_object_uses_the_parity_the_storage_class_configures() {
    let info = object_info();
    let drives: Vec<_> = (0..6)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set_with_storage_class(
        drives.iter().map(|disk| Some(disk.clone() as Arc<dyn StorageAPI>)).collect(),
        1,
    );

    set.decom_tiered_object(
        "reports",
        "report.csv",
        info.clone(),
        ObjectOptions { data_movement: true, ..Default::default() },
    )
    .await
    .unwrap();

    let stored = drives[0]
        .read_version(
            &Ctx::background(),
            VersionLoc {
                path: StoragePath::new("reports", "report.csv"),
                version_id: info.version_id.clone().into(),
                ..Default::default()
            },
            ReadOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(stored.erasure.data_blocks, 5, "the configured parity of one leaves five data drives");
    assert_eq!(stored.erasure.parity_blocks, 1, "the configuration wins over the default parity of the set");
}

#[tokio::test]
async fn a_metadata_update_purges_a_version_whose_copies_are_missing_beyond_the_parity() {
    let info = object_info();
    let holding = drive_with(info.clone(), 0);
    let set = erasure_set(vec![
        Some(holding.clone() as Arc<dyn StorageAPI>),
        missing_version(),
        missing_version(),
        missing_version(),
    ]);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };

    let Err(error) = set.put_object_tags("reports", "report.csv", "readiness=approved", options).await
    else {
        panic!("a version no quorum can read cannot be tagged");
    };
    assert!(is_err_version_not_found(&error), "the purge answers that the version is gone: {error:#}");
}

#[tokio::test]
async fn a_metadata_update_keeps_a_version_when_an_unreachable_drive_makes_the_purge_unsafe() {
    let info = object_info();
    let holding = drive_with(info.clone(), 0);
    let set = erasure_set(vec![
        Some(holding.clone() as Arc<dyn StorageAPI>),
        missing_version(),
        Some(Arc::new(drive::MetadataDrive::new(Err(StorageError::DiskNotFound))) as Arc<dyn StorageAPI>),
        Some(Arc::new(drive::MetadataDrive::new(Err(StorageError::FaultyDisk))) as Arc<dyn StorageAPI>),
    ]);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };

    let Err(error) = set.put_object_tags("reports", "report.csv", "readiness=approved", options).await
    else {
        panic!("a read that cannot tell the object is dangling must not tag it");
    };
    assert!(is_err_read_quorum(&error), "{error:#}");
    let kept = holding
        .read_xl(&Ctx::background(), "reports".to_string(), "report.csv".to_string(), false)
        .await
        .unwrap();
    assert!(!kept.buf.unwrap().is_empty(), "an unsafe purge may not remove the last copy");
}

#[tokio::test]
async fn a_metadata_update_of_torn_copies_neither_purges_nor_reports_the_version_absent() {
    let info = object_info();
    let holding = drive_with(info.clone(), 0);
    let torn: Vec<_> = (0..3)
        .map(|_| Arc::new(drive::MetadataDrive::new(Err(StorageError::FileCorrupt))))
        .collect();
    let set = erasure_set(vec![
        Some(holding.clone() as Arc<dyn StorageAPI>),
        Some(torn[0].clone() as Arc<dyn StorageAPI>),
        Some(torn[1].clone() as Arc<dyn StorageAPI>),
        Some(torn[2].clone() as Arc<dyn StorageAPI>),
    ]);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };

    let Err(error) = set.put_object_tags("reports", "report.csv", "readiness=approved", options).await
    else {
        panic!("torn metadata cannot be tagged");
    };
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "the drives report torn metadata: {error:#}");
    let kept = holding
        .read_xl(&Ctx::background(), "reports".to_string(), "report.csv".to_string(), false)
        .await
        .unwrap();
    assert!(!kept.buf.unwrap().is_empty(), "unreadable metadata is not proof that the object is dangling");
}

#[tokio::test]
async fn a_metadata_update_refuses_copies_that_disagree_about_the_part_they_hold() {
    let info = object_info();
    let error = diverging_part_copies(&info)
        .put_object_metadata(
            "reports",
            "report.csv",
            ObjectOptions {
                versioned: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(
        is_err_read_quorum(&error),
        "the parity quorum is there, the metadata quorum is not: {error:#}"
    );
}
