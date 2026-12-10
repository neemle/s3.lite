use super::*;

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
