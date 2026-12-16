use super::*;

#[test]
fn heal_drive_statuses_preserve_endpoint_order_and_distinguish_missing_and_offline_formats() {
    use crate::{admin_types, formats_to_drives_info};

    let endpoints = in_memory_endpoints(5);
    let mut format = FormatErasureV3::default();
    format.erasure.this = "online-format".to_string();
    let formats = [Some(format), None, None, None, None];
    let errors = [
        None,
        Some(StorageError::UnformattedDisk.into()),
        Some(StorageError::DiskNotFound.into()),
        Some(anyhow!("bad drive format")),
        None,
    ];
    let drives = formats_to_drives_info(&endpoints, &formats, &errors);
    assert_eq!(
        drives.iter().map(|disk| disk.state.as_str()).collect::<Vec<_>>(),
        [
            admin_types::DRIVE_STATE_OK,
            admin_types::DRIVE_STATE_MISSING,
            admin_types::DRIVE_STATE_OFFLINE,
            admin_types::DRIVE_STATE_CORRUPT,
            admin_types::DRIVE_STATE_CORRUPT,
        ]
    );
    for (index, disk) in drives.iter().enumerate() {
        assert_eq!(disk.endpoint, endpoints[index].string());
        assert_eq!(disk.uuid, if index == 0 { "online-format" } else { "" });
    }
}

#[test]
fn each_supported_hash_algorithm_uses_its_documented_hash_and_rejects_a_missing_set() {
    use crate::set_index;
    use s3lite_erasure::cmd::{
        FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1 as CRC,
        FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V2 as SIP_V2,
        FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3 as SIP_V3,
    };

    let deployment = std::array::from_fn(|index| index as u8);
    let deps = crate::ObjectLayerDeps::standalone();
    let hash_key = |algo: &str, key: &str, cardinality: i32, deployment: [u8; 16]| set_index(deps.shard_format.as_ref(), algo, key, cardinality, deployment);
    // Published CRC-32 and SipHash-2-4 check vectors reduced to seven slots.
    assert_eq!(hash_key(CRC, "123456789", 7, deployment), (0xcbf4_3926u64 % 7) as i32);
    assert_eq!(hash_key(SIP_V2, "", 7, deployment), (0x726f_db47_dd0e_0e31u64 % 7) as i32);
    assert_eq!(hash_key(CRC, "123456789", 7, deployment), 5);
    assert_eq!(hash_key(SIP_V2, "", 7, deployment), 5);
    assert_eq!(hash_key(SIP_V3, "", 7, deployment), 5);
    assert_eq!(hash_key("unknown", "reports", 7, deployment), -1);
    assert_eq!(hash_key(CRC, "reports", 0, deployment), -1);
    assert_eq!(hash_key(SIP_V3, "reports", -1, deployment), -1);
}

#[tokio::test]
async fn invalid_format_shapes_are_refused_before_initializing_any_endpoint() {
    let deps = crate::ObjectLayerDeps::standalone();
    let empty = Endpoints::default();
    let endpoints = in_memory_endpoints(2);
    for (endpoints, set_count, set_drive_count) in [(&empty, 1, 2), (&endpoints, 0, 2), (&endpoints, 1, 0)] {
        let pool = FormatPool {
            first_disk: true,
            endpoints,
            pool_count: 1,
            set_count,
            set_drive_count,
            deployment_id: "",
        };
        let result = wait_for_format_erasure(&deps, &pool).await;
        assert!(s3lite_errkit::has(
            &result.err().expect("invalid shape"),
            &RequestError::InvalidArgument
        ));
    }
}

#[tokio::test]
async fn cluster_listing_excludes_buckets_seen_on_a_single_peer_and_delete_is_idempotent() {
    let ctx = s3lite_ctx::Ctx::background();
    let peers = [
        Arc::new(MemoryBucketPeer { delete_error: Some(StorageError::VolumeNotFound), ..MemoryBucketPeer::new("one", 0, &["published", "stale"]) }),
        Arc::new(MemoryBucketPeer { delete_error: Some(StorageError::VolumeNotFound), ..MemoryBucketPeer::new("two", 0, &["published"]) }),
        Arc::new(MemoryBucketPeer { delete_error: Some(StorageError::VolumeNotFound), ..MemoryBucketPeer::new("three", 0, &[]) }),
        Arc::new(MemoryBucketPeer { delete_error: Some(StorageError::VolumeNotFound), ..MemoryBucketPeer::new("four", 0, &[]) }),
    ];
    let cluster = cluster_with(&peers, 1);
    let list = cluster.list_buckets(&ctx, Default::default()).await.unwrap();
    assert_eq!(list.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(), ["published"]);
    cluster.delete_bucket(&ctx, "retired", Default::default()).await.unwrap();
    assert!(peers.iter().all(|peer| *peer.calls.lock() == [BucketCall::Delete("retired".into())]));
}

#[tokio::test]
async fn cluster_creation_and_lookup_both_surface_their_failed_pool_quorum() {
    let ctx = s3lite_ctx::Ctx::background();
    let peers = ["one", "two", "three"].map(|id| Arc::new(MemoryBucketPeer {
        make_error: Some(StorageError::VolumeExists), ..MemoryBucketPeer::new(id, 0, &[])
    }));
    let cluster = cluster_with(&peers, 1);
    let missing = cluster.get_bucket_info(&ctx, "retired", Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &StorageError::VolumeNotFound));
    let already_created = cluster.make_bucket(&ctx, "published", Default::default()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::BucketExists>(&already_created).is_some(), "{already_created:?}");
}

#[tokio::test]
async fn cluster_heal_reports_responding_peers_and_distinguishes_read_from_write_quorum() {
    let ctx = s3lite_ctx::Ctx::background();
    let healthy = |name| Arc::new(MemoryBucketPeer::new(name, 0, &["published"]));
    let failing = |name, error| Arc::new(MemoryBucketPeer {
        heal_error: Some(error), ..MemoryBucketPeer::new(name, 0, &["published"])
    });
    let peers = [healthy("one"), healthy("two"), healthy("three"), failing("four", StorageError::DiskAccessDenied), failing("five", StorageError::DiskNotFound)];
    let options = crate::admin_types::HealOpts { recreate: true, ..Default::default() };
    let cluster = cluster_with(&peers, 1);
    let confirmed = cluster.heal_bucket(&ctx, "published", options.clone()).await.unwrap();
    assert_eq!(confirmed.after.drives.iter().map(|drive| drive.endpoint.as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);

    let partial = [peers[0].clone(), peers[1].clone(), peers[3].clone(), peers[4].clone(), failing("six", StorageError::FaultyDisk)];
    let write_failure = cluster_with(&partial, 1).heal_bucket(&ctx, "published", options.clone()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::InsufficientWriteQuorum>(&write_failure).is_some(), "{write_failure:?}");

    let unavailable = [failing("one", StorageError::VolumeNotEmpty), failing("two", StorageError::VolumeNotEmpty), failing("three", StorageError::VolumeNotEmpty)];
    let read_failure = cluster_with(&unavailable, 1).heal_bucket(&ctx, "published", options).await.unwrap_err();
    assert!(s3lite_errkit::has(&read_failure, &StorageError::VolumeNotEmpty), "{read_failure:?}");
}

#[tokio::test]
async fn bucket_reads_merge_each_pools_quorum_and_keep_peer_failures_typed() {
    let ctx = s3lite_ctx::Ctx::background();
    let peers = [
        Arc::new(MemoryBucketPeer::new("first", 0, &["shared", "reports"])),
        Arc::new(MemoryBucketPeer::new("second", 0, &["reports", "shared"])),
        Arc::new(MemoryBucketPeer::new("third", 1, &["shared", "archive"])),
        Arc::new(MemoryBucketPeer::new("fourth", 1, &["archive", "shared"])),
    ];
    let cluster = cluster_with(&peers, 2);
    let buckets = cluster.list_buckets(&ctx, Default::default()).await.unwrap();
    assert_eq!(
        buckets.iter().map(|bucket| bucket.name.as_str()).collect::<Vec<_>>(),
        ["archive", "reports", "shared"]
    );
    assert_eq!(
        cluster
            .get_bucket_info(&ctx, "shared", Default::default())
            .await
            .unwrap()
            .name,
        "shared"
    );

    let mut failed = MemoryBucketPeer::new("failed", 1, &[]);
    failed.list_error = Some(StorageError::VolumeNotFound);
    let failed = Arc::new(failed);
    let separate_pool_failed = cluster_with(&[peers[0].clone(), peers[1].clone(), failed.clone(), failed], 2);
    let error = separate_pool_failed
        .list_buckets(&ctx, Default::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound));
    let empty = cluster_with(&[], 0);
    let error = empty
        .get_bucket_info(&ctx, "archive", Default::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::BucketNotFound>(&error).is_some());
}

#[tokio::test]
async fn a_failed_bucket_delete_rolls_back_unless_recreation_is_disabled() {
    let ctx = s3lite_ctx::Ctx::background();
    let peers = [
        Arc::new(MemoryBucketPeer {
            delete_error: Some(StorageError::VolumeNotEmpty),
            ..MemoryBucketPeer::new("first", 0, &[])
        }),
        Arc::new(MemoryBucketPeer {
            delete_error: Some(StorageError::VolumeNotEmpty),
            ..MemoryBucketPeer::new("second", 0, &[])
        }),
        Arc::new(MemoryBucketPeer::new("third", 0, &[])),
    ];
    let cluster = cluster_with(&peers, 1);
    let error = cluster
        .delete_bucket(&ctx, "archive", Default::default())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::BucketNotEmpty>(&error).is_some());
    let options = crate::DeleteBucketOptions {
        no_recreate: true,
        ..Default::default()
    };
    let error = cluster.delete_bucket(&ctx, "archive", options).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, crate::BucketNotEmpty>(&error).is_some());
    for peer in &peers {
        assert_eq!(
            peer.calls.lock().as_slice(),
            [
                BucketCall::Delete("archive".to_string()),
                BucketCall::Create("archive".to_string()),
                BucketCall::Delete("archive".to_string()),
            ]
        );
    }
}

#[tokio::test]
async fn bucket_healing_probes_absence_and_preserves_each_peers_drive_report() {
    let ctx = s3lite_ctx::Ctx::background();
    let first = Arc::new(MemoryBucketPeer::new("first", 0, &[]));
    let second = Arc::new(MemoryBucketPeer::new("second", 0, &[]));
    let cluster = cluster_with(&[first.clone(), second.clone()], 1);
    let healed = cluster.heal_bucket(&ctx, "archive", Default::default()).await.unwrap();
    assert_eq!(healed.bucket, "archive");
    assert_eq!(healed.set_count, -1);
    assert_eq!(
        healed
            .before
            .drives
            .iter()
            .map(|drive| drive.endpoint.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!(
        healed
            .after
            .drives
            .iter()
            .map(|drive| drive.state.as_str())
            .collect::<Vec<_>>(),
        ["after", "after"]
    );

    let forced = crate::admin_types::HealOpts {
        recreate: true,
        ..Default::default()
    };
    cluster.heal_bucket(&ctx, "archive", forced).await.unwrap();
    for peer in [first, second] {
        assert_eq!(
            peer.calls.lock().as_slice(),
            [
                BucketCall::Inspect("archive".to_string()),
                BucketCall::Heal {
                    bucket: "archive".to_string(),
                    recreate: false,
                    remove: true
                },
                BucketCall::Heal {
                    bucket: "archive".to_string(),
                    recreate: true,
                    remove: false
                },
            ]
        );
    }
}
