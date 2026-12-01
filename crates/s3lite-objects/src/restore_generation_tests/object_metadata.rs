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
