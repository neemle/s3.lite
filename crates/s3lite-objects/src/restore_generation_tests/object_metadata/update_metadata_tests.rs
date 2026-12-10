use super::*;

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
