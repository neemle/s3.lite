use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_answers_the_health_the_storage_and_the_drives_of_the_node() {
    let (pools, _) = formatted_writable_pools(2, 4);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    assert!(layer.as_any().downcast_ref::<ErasureServerPools>().is_some(), "the surface hands back the node it wraps");
    assert!(!layer.legacy(), "a node of the v3 distribution algorithm is not a legacy deployment");

    let backend = layer.backend_info();
    assert_eq!(backend.type_, admin_types::ERASURE, "the object layer of a node of pools is an erasure backend");
    assert_eq!(backend.drives_per_set, [4, 4], "both pools of the node hold one set of four drives");
    assert_eq!(backend.total_sets, [1, 1]);
    assert_eq!(backend.standard_sc_parity, 2, "a set of four drives keeps two of them for parity");
    assert_eq!(backend.standard_sc_data, [2, 2], "the same set writes two data blocks");

    assert_eq!(layer.set_drive_counts(), [4, 4], "the stripe size of each pool in order");
    let disks = layer.get_disks(0, 0).unwrap();
    assert_eq!(disks.len(), 4, "the surface hands the drives of the first set of the first pool");
    match layer.get_disks(0, 1) {
        Err(missing) => assert!(format!("{missing}").contains("not found"), "a set the node does not have is refused: {missing}"),
        Ok(disks) => panic!("the second set of a pool with one set must not answer {} drives", disks.len()),
    }

    let local = layer.local_storage_info(&ctx, false).await;
    assert_eq!(local.disks.len(), 8, "the node reports every drive it holds");
    assert_eq!(local.backend.drives_per_set, [4, 4]);
    let cluster = layer.storage_info(&ctx, false).await;
    assert_eq!(cluster.disks.len(), local.disks.len(), "a node with no peers answers its own drives");

    let health = layer.health(&ctx, HealthOptions::default()).await;
    assert!(health.healthy && health.healthy_read, "a node whose every set holds a full quorum is healthy");
    assert_eq!(health.es_health.len(), 2, "the health of each of the two sets is answered");

    layer.shutdown(&ctx).await.expect("the shutdown of the node ends well");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_surface_runs_the_healing_and_the_tier_of_the_node() {
    let (pools, _) = formatted_writable_pools(1, 4);
    install_tier_services(&pools);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    let written = ObjectLayer::put_object(&layer, &ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), body_of(WRITABLE_BYTES), ObjectOptions::default())
        .await
        .unwrap();

    let format = layer.heal_format(&ctx, false).await;
    match format {
        Ok(item) => assert_eq!(item.detail, "disk-format", "the heal of the format answers the format it looked at"),
        Err(error) => assert!(find_err::<_, ErasureError>(&error).is_some(), "the drives already carry the format of the node: {error:#}"),
    }

    let bucket = layer.heal_bucket(&ctx, WRITABLE_BUCKET, admin_types::HealOpts::default()).await.unwrap();
    assert_eq!(bucket.bucket, WRITABLE_BUCKET, "the heal of a bucket answers the bucket it healed");

    let (item, error) = layer.heal_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), "", admin_types::HealOpts::default()).await;
    assert_eq!(item.object, SURFACE_OBJECT, "the heal of one name answers that name");
    assert!(error.is_none(), "a name every drive of its set holds needs no healing: {}", error.map(|error| format!("{error:#}")).unwrap_or_default());

    let record = Arc::new(Mutex::new(Vec::new()));
    layer
        .heal_objects(&ctx, BucketPrefix::new(WRITABLE_BUCKET, ""), admin_types::HealOpts { recursive: true, ..Default::default() }, healing(record.clone()))
        .await
        .expect("the heal of the whole bucket ends well");
    assert_eq!(record.lock().unwrap().as_slice(), [format!("{WRITABLE_BUCKET}/{SURFACE_OBJECT}")], "the healer of the administration is handed the one name of the bucket");

    layer
        .check_abandoned_parts(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, admin_types::HealOpts { remove: true, ..Default::default() })
        .await
        .expect("the removal of abandoned parts of a name ends well");

    layer
        .transition_object(&ctx, WRITABLE_BUCKET, SURFACE_OBJECT, transition_options(&written, TIER_NAME))
        .await
        .expect("the version moves to the tier of the node");

    let refused = layer
        .restore_transitioned_object(&ctx, WRITABLE_BUCKET, "a-name-nothing-wrote", ObjectOptions { transition: TransitionOptions { restore_expiry: s3lite_time::Timestamp::from_secs_nanos(1_800_000_000, 0), ..Default::default() }, version_id: NULL_VERSION_ID.to_string(), ..Default::default() })
        .await
        .unwrap_err();
    assert!(is_err_version_not_found(&refused), "a restore of a name no pool holds answers the absence of the version: {refused:#}");

    let refused = layer
        .decom_tiered_object(&ctx, ObjectRef::new(WRITABLE_BUCKET, SURFACE_OBJECT), FileInfo::default(), ObjectOptions { data_movement: true, src_pool_idx: 0, ..Default::default() })
        .await
        .unwrap_err();
    assert!(format!("{refused}").contains("decommissioning"), "a node with one pool has nowhere to move a tiered version to: {refused}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_namespace_scan_of_a_node_that_holds_no_bucket_answers_one_empty_update() {
    let (pools, _) = writable_pools(1, 4);
    let layer = surface(&pools);
    let ctx = Ctx::background();

    layer.delete_bucket(&ctx, WRITABLE_BUCKET, DeleteBucketOptions::default()).await.expect("the bucket of the node is removed");
    assert!(layer.list_buckets(&ctx, BucketOptions::default()).await.unwrap().is_empty(), "the node holds no bucket any more");

    let (updates, mut received) = tokio::sync::mpsc::channel::<DataUsageInfo>(8);
    layer.ns_scanner(&ctx, updates, 0, admin_types::HEAL_NORMAL_SCAN).await.expect("the scan of a node without buckets ends well");
    let update = received.recv().await.expect("a node without buckets still answers one update of the usage");
    assert_eq!(update.objects_total_count, 0, "the empty node scanned no object");
    let closed = tokio::time::timeout(std::time::Duration::from_secs(5), received.recv()).await.expect("the scan closes the channel of its updates");
    assert!(closed.is_none(), "no update follows the one the empty node answered");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_of_the_format_of_a_node_whose_format_lock_is_held_for_longer_than_it_waits_gives_up() {
    let (pools, _) = writable_pools(1, 4);
    let held = pools.new_ns_lock(pools.sys().meta(), &[FORMAT_CONFIG_FILE]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the format yet");
    pools.deps.operation_timeout.timeout.store(std::time::Duration::from_millis(100).as_nanos() as i64, std::sync::atomic::Ordering::SeqCst);

    let error = pools.heal_format(&Ctx::background(), false).await.expect_err("another healer holds the format");
    held.unlock_exclusive(holder);

    assert!(s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some(), "{error:#}");
}
