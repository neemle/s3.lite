use super::*;

#[tokio::test]
async fn replica_metadata_copy_keeps_locally_newer_hold_and_tags() {
    let mut info = object_info();
    let revision = "2026-11-28T10:00:00.000000002Z";
    info.metadata.extend(HashMap::from([
        (legal_hold_key(), "ON".into()),
        (legal_hold_timestamp_key(), revision.into()),
        (xhttp::AMZ_OBJECT_TAGGING.into(), "status=approved".into()),
        (tagging_timestamp_key(), revision.into()),
    ]));
    let set = erasure_set_with_version(&info);
    let source = address(&info);
    let version = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let mut incoming = set
        .get_object_info(source.bucket, source.object, version.clone())
        .await
        .unwrap();
    let original = "2026-11-28T10:00:00.000000001Z";
    incoming.metadata_only = true;
    incoming.user_defined.extend(HashMap::from([
        (legal_hold_key(), "OFF".into()),
        (legal_hold_timestamp_key(), original.into()),
        (xhttp::AMZ_OBJECT_TAGGING.into(), "status=draft".into()),
        (tagging_timestamp_key(), original.into()),
    ]));
    let options = ObjectOptions {
        replica_lock_reconcile: true,
        replication_request: true,
        ..version.clone()
    };
    let copied = set
        .copy_object(CopySpec {
            src_bucket: source.bucket,
            src_object: source.object,
            dst_bucket: source.bucket,
            dst_object: source.object,
            src_info: incoming,
            src_opts: version.clone(),
            dst_opts: options,
        })
        .await
        .unwrap();
    assert_eq!(copied.user_defined[&legal_hold_key()], "ON");
    let persisted = set
        .get_object_info(source.bucket, source.object, version)
        .await
        .unwrap();
    assert_eq!(persisted.user_tags, "status=approved");
    assert_eq!(persisted.user_defined[&tagging_timestamp_key()], revision);
    assert_eq!(persisted.user_defined[&legal_hold_timestamp_key()], revision);
}

#[tokio::test]
async fn replica_metadata_copy_uses_the_pooled_lookup_to_preserve_a_hold() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let source = address(&info);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let mut protected = info.clone();
    let revision = "2026-11-28T10:00:00.000000002Z";
    protected.metadata.insert(legal_hold_key(), "ON".into());
    protected.metadata.insert(legal_hold_timestamp_key(), revision.into());
    let other_pool = erasure_set_with_version(&protected);
    let mut incoming = set
        .get_object_info(source.bucket, source.object, options.clone())
        .await
        .unwrap();
    incoming.metadata_only = true;
    let copied = set
        .copy_object(CopySpec {
            src_bucket: source.bucket,
            src_object: source.object,
            dst_bucket: source.bucket,
            dst_object: source.object,
            src_info: incoming,
            src_opts: options.clone(),
            dst_opts: ObjectOptions {
                replica_object_info: Some(replica_lookup(other_pool)),
                replica_lock_reconcile: true,
                ..options.clone()
            },
        })
        .await
        .unwrap();
    assert_eq!(copied.version_id, info.version_id);
    let persisted = set
        .get_object_info(source.bucket, source.object, options)
        .await
        .unwrap();
    assert_eq!(persisted.user_defined[&legal_hold_key()], "ON");
    assert_eq!(persisted.user_defined[&legal_hold_timestamp_key()], revision);
}

#[tokio::test]
async fn a_replica_copy_does_not_overwrite_metadata_when_the_protection_lookup_loses_quorum() {
    let mut info = object_info();
    info.metadata.insert("content-type".into(), "text/csv".into());
    let set = erasure_set_with_version(&info);
    let other_pool = erasure_set(vec![Some(drive_with(info.clone(), 0)), None, None, None]);
    let source = address(&info);
    let options = ObjectOptions {
        versioned: true,
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let mut incoming = set
        .get_object_info(source.bucket, source.object, options.clone())
        .await
        .unwrap();
    incoming.metadata_only = true;
    incoming
        .user_defined
        .insert("content-type".into(), "application/csv".into());
    let copy = CopySpec {
        src_bucket: source.bucket,
        src_object: source.object,
        dst_bucket: source.bucket,
        dst_object: source.object,
        src_info: incoming,
        src_opts: options.clone(),
        dst_opts: ObjectOptions {
            replica_object_info: Some(replica_lookup(other_pool)),
            replica_lock_reconcile: true,
            ..options.clone()
        },
    };
    let error = set.copy_object(copy).await.unwrap_err();
    assert!(is_err_read_quorum(&error), "{error:#}");

    let retained = set
        .get_object_info(source.bucket, source.object, options)
        .await
        .unwrap();
    assert_eq!(retained.content_type, "text/csv");
    assert_eq!(retained.mod_time, info.mod_time);
}

#[tokio::test]
async fn a_copy_that_cannot_commit_a_new_reference_reports_write_quorum_loss() {
    let info = object_info();
    let drives: Vec<_> = (0..4).map(|index| drive_with(info.clone(), index)).collect();
    let set = erasure_set(
        drives
            .iter()
            .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    let source = address(&info);
    let options = ObjectOptions {
        version_id: info.version_id.clone(),
        versioned: true,
        ..Default::default()
    };
    let mut original = set
        .get_object_info(source.bucket, source.object, options.clone())
        .await
        .unwrap();
    original.metadata_only = true;
    original.version_only = true;
    drives[0].fail_next_write();
    drives[1].fail_next_write();
    let error = set
        .copy_object(CopySpec {
            src_bucket: source.bucket,
            src_object: source.object,
            dst_bucket: source.bucket,
            dst_object: source.object,
            src_info: original,
            src_opts: options.clone(),
            dst_opts: ObjectOptions {
                versioned: true,
                ..Default::default()
            },
        })
        .await
        .unwrap_err();
    assert!(is_err_write_quorum(&error), "{error:#}");
    let retained = set
        .get_object_info(source.bucket, source.object, options)
        .await
        .unwrap();
    assert_eq!(retained.mod_time, info.mod_time);
    assert_eq!(retained.version_id, info.version_id);
}

#[tokio::test]
async fn copy_object_refuses_a_request_that_asks_to_move_the_data() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let source = address(&info);
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let src_info = set
        .get_object_info(source.bucket, source.object, options.clone())
        .await
        .unwrap();
    let error = set
        .copy_object(CopySpec {
            src_bucket: source.bucket,
            src_object: source.object,
            dst_bucket: source.bucket,
            dst_object: source.object,
            src_info,
            src_opts: options.clone(),
            dst_opts: options,
        })
        .await
        .unwrap_err();
    assert!(
        error.downcast_ref::<NotImplemented>().is_some(),
        "CopyObject only ever writes metadata: {error:#}"
    );
}

#[tokio::test]
async fn a_quiet_metadata_copy_replaces_a_null_version_without_the_lock_or_the_audit() {
    let mut info = object_info();
    info.version_id = NULL_VERSION_ID.into();
    info.metadata.insert("content-type".into(), "text/csv".into());
    let set = erasure_set_with_version(&info);
    lifecycle_policy::install_with_lock(&set, None, false);
    let source = address(&info);
    let options = ObjectOptions {
        version_id: NULL_VERSION_ID.into(),
        no_audit_log: true,
        no_lock: true,
        ..Default::default()
    };
    let mut src_info = set
        .get_object_info(source.bucket, source.object, options.clone())
        .await
        .unwrap();
    src_info.metadata_only = true;
    src_info
        .user_defined
        .insert("content-type".into(), "application/csv".into());
    let copied = set
        .copy_object(CopySpec {
            src_bucket: source.bucket,
            src_object: source.object,
            dst_bucket: source.bucket,
            dst_object: source.object,
            src_info,
            src_opts: options.clone(),
            dst_opts: options.clone(),
        })
        .await
        .unwrap();
    assert!(
        copied.version_id.is_empty(),
        "a non-versioned bucket answers no version id: {:?}",
        copied.version_id
    );
    assert_eq!(copied.content_type, "application/csv");
    let stored = set
        .get_object_info(source.bucket, source.object, options)
        .await
        .unwrap();
    assert_eq!(stored.content_type, "application/csv");
    assert!(stored.mod_time > info.mod_time, "a copy without a stated mtime stamps the present");
}
