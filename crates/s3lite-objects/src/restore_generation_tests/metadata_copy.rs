use super::*;
use s3lite_ports::ports::object::CopySpec;
use std::sync::atomic::{AtomicUsize, Ordering};

fn replica_lookup(pool: ErasureObjects) -> GetObjectInfoFn {
    Arc::new(move |_: Ctx, bucket: String, object: String, options: ObjectOptions| {
        assert!(options.no_lock);
        assert!(options.replication_request);
        let pool = pool.clone();
        Box::pin(async move { pool.get_object_info(&bucket, &object, options).await })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replica_copy_preserves_a_held_version_when_the_new_reference_has_different_bytes() {
    use crate::internal::hash;
    use s3lite_ports::ports::object::ObjectRef;
    use s3lite_types::reloc::readers::new_put_obj_reader;
    use std::io::Cursor;
    use tokio::io::AsyncReadExt;

    let object = ObjectRef::new("reports", "report.csv");
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let held = set
        .put_object(
            object.bucket,
            object.object,
            &mut object_upload::hello_body(),
            ObjectOptions {
                user_defined: HashMap::from([(legal_hold_key(), "ON".into())]),
                ..options.clone()
            },
        )
        .await
        .unwrap();
    let body = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"world")))),
        hash::Options {
            size: 5,
            actual_size: 5,
            ..Default::default()
        },
    )
    .unwrap();
    let incoming = set
        .put_object(
            object.bucket,
            object.object,
            &mut new_put_obj_reader(Arc::new(body)),
            options.clone(),
        )
        .await
        .unwrap();
    let source = ObjectOptions {
        version_id: incoming.version_id.clone(),
        ..options.clone()
    };
    let mut incoming = incoming;
    incoming.metadata_only = true;
    incoming.version_only = true;
    let destination = ObjectOptions {
        version_id: held.version_id.clone(),
        replica_lock_reconcile: true,
        replication_request: true,
        ..options.clone()
    };

    let error = set
        .copy_object(CopySpec {
            src_bucket: object.bucket,
            src_object: object.object,
            dst_bucket: object.bucket,
            dst_object: object.object,
            src_info: incoming,
            src_opts: source,
            dst_opts: destination,
        })
        .await
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<ObjectLocked>().unwrap().version_id,
        held.version_id
    );

    let held_version = ObjectOptions {
        version_id: held.version_id,
        ..options
    };
    let mut opened = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), held_version)
        .await
        .unwrap();
    assert_eq!(opened.obj_info.user_defined[&legal_hold_key()], "ON");
    let mut bytes = Vec::new();
    opened.reader.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"hello");
}

#[tokio::test]
async fn replacing_latest_metadata_keeps_the_source_version_and_etag() {
    let mut info = object_info();
    info.metadata.insert("etag".into(), "etag-csv".into());
    let set = erasure_set_with_version(&info);
    let source = address(&info);
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let mut src_info = set
        .get_object_info(source.bucket, source.object, options.clone())
        .await
        .unwrap();
    src_info.metadata_only = true;
    src_info.user_defined.insert("content-type".into(), "text/csv".into());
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
    assert_eq!(copied.version_id, info.version_id);
    assert!(copied.mod_time > info.mod_time);
    let latest = set
        .get_object_info(source.bucket, source.object, options)
        .await
        .unwrap();
    assert_eq!(latest.version_id, info.version_id);
    assert_eq!(latest.mod_time, copied.mod_time);
    assert_eq!(latest.e_tag, "etag-csv");
    assert_eq!(latest.content_type, "text/csv");
}

#[tokio::test]
async fn versioned_metadata_copy_assigns_a_destination_version_when_omitted() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let source = address(&info);
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let original = ObjectOptions {
        version_id: info.version_id.clone(),
        ..options.clone()
    };
    let mut src_info = set
        .get_object_info(source.bucket, source.object, original.clone())
        .await
        .unwrap();
    src_info.metadata_only = true;
    src_info.version_only = true;
    src_info.user_defined.insert("content-type".into(), "text/csv".into());
    let copied = set
        .copy_object(CopySpec {
            src_bucket: source.bucket,
            src_object: source.object,
            dst_bucket: source.bucket,
            dst_object: source.object,
            src_info,
            src_opts: original.clone(),
            dst_opts: options.clone(),
        })
        .await
        .unwrap();
    assert!(uuid::Uuid::parse_str(&copied.version_id).is_ok());
    assert_ne!(copied.version_id, info.version_id);
    assert!(copied.is_latest);
    let latest = set
        .get_object_info(source.bucket, source.object, options)
        .await
        .unwrap();
    assert_eq!(latest.version_id, copied.version_id);
    let old = set
        .get_object_info(source.bucket, source.object, original)
        .await
        .unwrap();
    assert_eq!(old.mod_time, info.mod_time);
    assert_ne!(old.content_type, latest.content_type);
}

#[tokio::test]
async fn retrying_a_metadata_copy_after_source_deletion_reports_the_delete_marker() {
    let info = object_info();
    let old_set = erasure_set_with_version(&info);
    let source = address(&info);
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let mut src_info = old_set
        .get_object_info(source.bucket, source.object, options.clone())
        .await
        .unwrap();
    src_info.metadata_only = true;
    let request = |src_opts| CopySpec {
        src_bucket: source.bucket,
        src_object: source.object,
        dst_bucket: source.bucket,
        dst_object: source.object,
        src_info: src_info.clone(),
        src_opts,
        dst_opts: options.clone(),
    };
    let absent = erasure_set((0..4).map(|_| missing_version()).collect());
    let error = absent.copy_object(request(options.clone())).await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");

    let mut marker = info.clone();
    marker.deleted = true;
    let set = erasure_set_with_version(&marker);
    let error = set.copy_object(request(options.clone())).await.unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
    let error = set
        .copy_object(request(ObjectOptions {
            version_id: info.version_id.clone(),
            ..options.clone()
        }))
        .await
        .unwrap_err();
    assert!(is_err_method_not_allowed(&error), "{error:#}");
}

#[tokio::test]
async fn a_metadata_copy_refuses_to_replace_a_protected_null_version() {
    let mut info = object_info();
    info.version_id = NULL_VERSION_ID.into();
    info.metadata.insert(legal_hold_key(), "ON".into());
    info.metadata.insert("content-type".into(), "text/csv".into());
    let set = erasure_set_with_version(&info);
    lifecycle_policy::install_with_lock(&set, None, true);
    let source = address(&info);
    let version = ObjectOptions {
        version_id: info.version_id.clone(),
        ..Default::default()
    };
    let mut src_info = set
        .get_object_info(source.bucket, source.object, version.clone())
        .await
        .unwrap();
    src_info.metadata_only = true;
    src_info
        .user_defined
        .insert("content-type".into(), "application/csv".into());
    let error = set
        .copy_object(CopySpec {
            src_bucket: source.bucket,
            src_object: source.object,
            dst_bucket: source.bucket,
            dst_object: source.object,
            src_info,
            src_opts: version.clone(),
            dst_opts: version.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<ObjectLocked>().unwrap().version_id,
        NULL_VERSION_ID
    );
    let kept = set
        .get_object_info(source.bucket, source.object, version)
        .await
        .unwrap();
    assert_eq!(kept.content_type, "text/csv");
    assert_eq!(kept.user_defined[&legal_hold_key()], "ON");
}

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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_replica_copy_asks_the_guard_about_the_bytes_of_the_version_it_replaces() {
    use s3lite_ports::ports::object::ObjectRef;

    for data_movement in [false, true] {
        let object = ObjectRef::new("reports", "report.csv");
        let set = erasure_set((0..4).map(|_| missing_version()).collect());
        let options = ObjectOptions { versioned: true, ..Default::default() };
        let replaced = set.put_object(object.bucket, object.object, &mut object_upload::hello_body(), options.clone()).await.unwrap();
        let staged = set.put_object(object.bucket, object.object, &mut object_upload::hello_body(), options.clone()).await.unwrap();

        let calls = Arc::new(AtomicUsize::new(0));
        let mut src_info = staged.clone();
        src_info.metadata_only = true;
        src_info.version_only = true;

        let copied = set
            .copy_object(CopySpec {
                src_bucket: object.bucket,
                src_object: object.object,
                dst_bucket: object.bucket,
                dst_object: object.object,
                src_info,
                src_opts: ObjectOptions { version_id: staged.version_id.clone(), ..options.clone() },
                dst_opts: ObjectOptions {
                    version_id: replaced.version_id.clone(),
                    replication_request: true,
                    data_movement,
                    replica_content_guard: Some(counting_guard(calls.clone())),
                    ..options.clone()
                },
            })
            .await
            .unwrap();

        assert_eq!(calls.load(Ordering::SeqCst), usize::from(!data_movement), "a replication copy reconciling no lock still checks the staged content, a copy that moves the data does not");
        assert_eq!(copied.version_id, replaced.version_id, "the copy lands on the version it was addressed to");
    }
}

#[tokio::test]
async fn a_copy_that_moves_the_data_skips_the_lookup_behind_the_null_version_overwrite_check() {
    let mut info = object_info();
    info.version_id = NULL_VERSION_ID.into();
    info.metadata.insert("content-type".into(), "text/csv".into());
    let set = erasure_set_with_version(&info);
    set.deps.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(LockOfTheBucket { lock_enabled: true })));
    let source = address(&info);

    for data_movement in [true, false] {
        let lookups = Arc::new(AtomicUsize::new(0));
        let options = ObjectOptions {
            version_id: NULL_VERSION_ID.into(),
            data_movement,
            replica_object_info: Some(counting_lookup(&set, lookups.clone())),
            ..Default::default()
        };
        let mut src_info = set.get_object_info(source.bucket, source.object, options.clone()).await.unwrap();
        src_info.metadata_only = true;
        src_info.user_defined.insert("content-type".into(), if data_movement { "application/csv".into() } else { "text/plain".into() });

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

        assert_eq!(copied.content_type, if data_movement { "application/csv" } else { "text/plain" });
        assert_eq!(lookups.load(Ordering::SeqCst), usize::from(!data_movement), "only a copy that leaves the bytes in place asks whether the null version it replaces is locked");
    }
}

#[tokio::test]
async fn a_replica_lock_reconcile_in_a_non_versioned_bucket_keeps_the_stored_hold() {
    let mut info = object_info();
    info.version_id = NULL_VERSION_ID.into();
    info.metadata.insert(legal_hold_key(), "ON".into());
    info.metadata.insert(legal_hold_timestamp_key(), "2024-01-01T00:00:00.000000000Z".into());
    let set = erasure_set_with_version(&info);
    let source = address(&info);
    let options = ObjectOptions {
        version_id: NULL_VERSION_ID.into(),
        ..Default::default()
    };
    let mut src_info = set
        .get_object_info(source.bucket, source.object, options.clone())
        .await
        .unwrap();
    src_info.metadata_only = true;
    src_info.user_defined.remove(&legal_hold_key());
    src_info.user_defined.remove(&legal_hold_timestamp_key());

    let copied = set
        .copy_object(CopySpec {
            src_bucket: source.bucket,
            src_object: source.object,
            dst_bucket: source.bucket,
            dst_object: source.object,
            src_info,
            src_opts: options.clone(),
            dst_opts: ObjectOptions {
                replica_lock_reconcile: true,
                ..options.clone()
            },
        })
        .await
        .unwrap();

    assert_eq!(copied.user_defined[&legal_hold_key()], "ON", "a replica write naming no hold keeps the hold the version already carries");
    let stored = set
        .get_object_info(source.bucket, source.object, options)
        .await
        .unwrap();
    assert_eq!(stored.user_defined[&legal_hold_key()], "ON");
}

/// A replica guard double that only counts the times the copy asked it about the staged bytes.
fn counting_guard(calls: Arc<AtomicUsize>) -> ReplicaContentGuardFn {
    Arc::new(move |_, _, _, _, _| {
        calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    })
}

/// A stored-version lookup double that counts the calls and reads through an unlocked pool lookup.
fn counting_lookup(pool: &ErasureObjects, calls: Arc<AtomicUsize>) -> GetObjectInfoFn {
    let pool = pool.clone();
    Arc::new(move |_: Ctx, bucket: String, object: String, mut options: ObjectOptions| {
        calls.fetch_add(1, Ordering::SeqCst);
        options.no_lock = true;
        let pool = pool.clone();
        Box::pin(async move { pool.get_object_info(&bucket, &object, options).await })
    })
}

// The Object Lock configuration of the bucket, as the overwrite check of a copy reads it.
struct LockOfTheBucket {
    lock_enabled: bool,
}

s3lite_service_core::impl_hub_any!(LockOfTheBucket);

#[async_trait::async_trait]
impl BucketObjectLockQueries for LockOfTheBucket {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<crate::internal::bucket::object::lock::Retention> {
        assert_eq!(bucket, "reports");
        Ok(crate::internal::bucket::object::lock::Retention {
            lock_enabled: self.lock_enabled,
            ..Default::default()
        })
    }
}

#[tokio::test]
async fn a_metadata_copy_refuses_a_source_whose_copies_disagree_about_the_part() {
    let info = object_info();
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let mut src_info = erasure_set_with_version(&info)
        .get_object_info("reports", "report.csv", options.clone())
        .await
        .unwrap();
    src_info.metadata_only = true;
    src_info.user_defined.insert("content-type".into(), "text/csv".into());
    let error = diverging_part_copies(&info)
        .copy_object(CopySpec {
            src_bucket: "reports",
            src_object: "report.csv",
            dst_bucket: "reports",
            dst_object: "report.csv",
            src_info,
            src_opts: options.clone(),
            dst_opts: options,
        })
        .await
        .unwrap_err();
    assert!(
        is_err_read_quorum(&error),
        "the source of the copy holds no metadata quorum: {error:#}"
    );
}
