use super::*;

#[test]
fn replica_lookup_uses_null_or_explicit_version_without_taking_another_lock() {
    for (requested, selected) in [
        ("", "null"),
        ("11111111-1111-4111-8111-111111111111", "11111111-1111-4111-8111-111111111111"),
    ] {
        let incoming = ObjectInfo { version_id: requested.to_owned(), ..Default::default() };
        let options = lookup_options(&incoming);
        assert_eq!(options.version_id, selected);
        assert!(options.no_lock && options.no_audit_log && options.replication_request);
        assert!(!options.data_movement);
    }
}

#[test]
fn staged_replica_restores_metadata_from_shard_order_to_drive_order() {
    let mut staged = staged_metadata(ObjectInfo::default());
    staged.file_info.erasure.distribution = vec![3, 1, 2];
    staged.metadata = [
        ("first-shard", 13),
        ("second-shard", 21),
        ("third-shard", 34),
    ].into_iter().map(|(name, size)| FileInfo { name: name.into(), size, ..Default::default() }).collect();
    staged.disks = vec![None; 3];

    let (drives, metadata) = staged.drive_order();
    assert_eq!(drives.len(), 3);
    assert!(drives.iter().all(Option::is_none));
    let restored = metadata.iter().map(|info| (info.name.as_str(), info.size, info.erasure.index)).collect::<Vec<_>>();
    assert_eq!(restored, [("third-shard", 34, 3), ("first-shard", 13, 1), ("second-shard", 21, 2)]);
}

#[tokio::test]
async fn staged_replica_checks_declared_size_and_refuses_unreconciled_content() {
    let mut staged = staged_metadata(ObjectInfo {
        version_id: "11111111-1111-4111-8111-111111111111".to_owned(),
        size: 25,
        parts: vec![
            ObjectPartInfo { number: 1, actual_size: 40, ..Default::default() },
            ObjectPartInfo { number: 2, actual_size: 60, ..Default::default() },
        ],
        user_defined: HashMap::from([
            (format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.to_owned()),
            (format!("{RESERVED_METADATA_PREFIX}actual-size"), "100".to_owned()),
        ]),
        ..Default::default()
    });
    assert!(staged.incoming.is_compressed());
    staged.check_declared_size().unwrap();
    let error = staged.open().await.err().expect("staged marker alone cannot replace data");
    let locked = error.downcast_ref::<ObjectLocked>().unwrap();
    assert_eq!((locked.bucket.as_str(), locked.object.as_str(), locked.version_id.as_str()),
        ("photos", "reports/", "11111111-1111-4111-8111-111111111111"));

    staged.options.replica_lock_reconcile = true;
    let actual_size = format!("{RESERVED_METADATA_PREFIX}actual-size");
    staged.incoming.user_defined.insert(actual_size.clone(), "99".to_owned());
    let error = staged.open().await.err().expect("the staged parts total 100");
    assert!(is_locked(&error));
    staged.incoming.user_defined.insert(actual_size, "unknown".to_owned());
    assert!(is_locked(&staged.check_declared_size().unwrap_err()));
}

#[tokio::test]
async fn a_staged_replica_compressed_with_a_scheme_this_server_does_not_know_is_never_read() {
    let mut staged = staged_metadata(ObjectInfo {
        version_id: "11111111-1111-4111-8111-111111111111".to_owned(),
        size: 25,
        parts: vec![
            ObjectPartInfo { number: 1, actual_size: 40, ..Default::default() },
            ObjectPartInfo { number: 2, actual_size: 60, ..Default::default() },
        ],
        user_defined: HashMap::from([
            (format!("{RESERVED_METADATA_PREFIX}compression"), "gzip-v9".to_owned()),
            (format!("{RESERVED_METADATA_PREFIX}actual-size"), "100".to_owned()),
        ]),
        ..Default::default()
    });
    staged.options.replica_lock_reconcile = true;
    assert!(staged.incoming.is_compressed(), "the peer says the object is compressed");
    staged.check_declared_size().unwrap();

    let error = staged.open().await.err().expect("the stored form of the stage cannot be resolved");
    assert_eq!(
        error.to_string(),
        "unknown compression scheme: gzip-v9",
        "the reader names the scheme it cannot decode instead of reading the stored bytes as plain"
    );
}

#[tokio::test]
async fn local_and_data_movement_stages_do_not_call_the_replica_guard() {
    let set = replica_set_without_drives();
    let guard: ReplicaContentGuardFn = Arc::new(|_, _, _, _, _| panic!("a local stage does not use the replica guard"));
    for replication_request in [false, true] {
        let options = ObjectOptions {
            replica_content_guard: Some(guard.clone()),
            replication_request,
            replica_lock_reconcile: replication_request,
            data_movement: replication_request,
            ..Default::default()
        };
        let staged = StagedReplica {
            bucket: "photos",
            object: "reports/monthly",
            stage_bucket: "staging",
            stage_object: "fixed-stage",
            metadata: &[],
            disks: &[],
            options: &options,
        };
        set.check_replica_content(&staged).await.unwrap();
    }
}

#[tokio::test]
async fn replicated_stage_passes_the_object_identity_and_open_outcome_to_the_guard() {
    let set = replica_set_without_drives();
    let options = ObjectOptions {
        replication_request: true,
        replica_content_guard: Some(Arc::new(|_, bucket, object, incoming, open| {
            Box::pin(async move {
                assert_eq!((bucket.as_str(), object.as_str()), ("photos", "reports/monthly"));
                assert_eq!((incoming.bucket.as_str(), incoming.name.as_str()), ("photos", "reports/monthly"));
                let error = open().await.err().expect("the marker stage has not reconciled protection");
                assert!(is_locked(&error));
                Err(error)
            })
        })),
        ..Default::default()
    };
    let staged = StagedReplica {
        bucket: "photos",
        object: "reports/monthly",
        stage_bucket: "staging",
        stage_object: "fixed-stage",
        metadata: &[],
        disks: &[],
        options: &options,
    };
    let error = set.check_replica_content(&staged).await.unwrap_err();
    let locked = error.downcast_ref::<ObjectLocked>().unwrap();
    assert_eq!((locked.bucket.as_str(), locked.object.as_str()), ("photos", "reports/monthly"));
}

#[tokio::test]
async fn a_version_nothing_protects_is_replaced_without_reading_either_content() {
    let stored = ObjectInfo { bucket: "bucket".to_string(), name: "object".to_string(), ..Default::default() };
    let (outcome, incoming, stored_reads) = verify(&ObjectInfo::default(), &stored, b"new", b"old").await;
    outcome.unwrap();
    assert_eq!((incoming.opened(), stored_reads.opened()), (0, 0));
}

#[tokio::test]
async fn a_delete_marker_protects_nothing() {
    let mut marker = held();
    marker.delete_marker = true;
    let (outcome, incoming, stored_reads) = verify(&ObjectInfo::default(), &marker, b"new", b"old").await;
    outcome.unwrap();
    assert_eq!((incoming.opened(), stored_reads.opened()), (0, 0));
}

#[tokio::test]
async fn a_protected_version_is_retransmitted_with_the_same_data_and_both_readers_are_closed() {
    let (outcome, incoming, stored_reads) = verify(&ObjectInfo::default(), &held(), b"same data", b"same data").await;
    outcome.unwrap();
    assert_eq!((incoming.opened(), incoming.closed()), (1, 1));
    assert_eq!((stored_reads.opened(), stored_reads.closed()), (1, 1));
    // Empty data is data too.
    verify(&ObjectInfo::default(), &held(), b"", b"").await.0.unwrap();
}

#[tokio::test]
async fn a_replica_with_other_data_is_refused_in_the_name_of_the_stored_version() {
    // The same length with one byte changed, a different length, and a prefix of the data.
    for replacement in [&b"same datA"[..], b"same data and more", b"same", b""] {
        let (outcome, incoming, stored_reads) = verify(&ObjectInfo { name: "other".to_string(), ..Default::default() }, &held(), replacement, b"same data").await;
        let error = outcome.unwrap_err();
        assert!(is_locked(&error), "{error:?}");
        assert_eq!(error.to_string(), "Object is WORM protected and cannot be overwritten: bucket/object(version-1)");
        assert_eq!((incoming.closed(), stored_reads.closed()), (1, 1), "the readers are closed after the comparison");
    }
}
