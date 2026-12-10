use super::*;

#[tokio::test]
async fn a_node_boots_two_pools_of_formatted_drives_and_registers_their_drives_as_local() {
    let ctx = Ctx::background().child();
    let first = new_format_erasure_v3(1, 4);
    let mut second = new_format_erasure_v3(1, 4);
    second.format_meta_v1.id = first.format_meta_v1.id.clone();
    let boot = boot_of(&ctx, &[first, second]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());
    let left_over = Arc::new(TestDrive::new("/data/pool-9/disk-0"));
    deps.drives.replace_map(HashMap::from([(left_over.endpoint.string(), left_over as Arc<dyn StorageAPI>)]));

    let pools = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .expect("two pools of one deployment boot as one node");

    assert_eq!(pools.server_pools.len(), 2);
    for (pool, server_pool) in pools.server_pools.iter().enumerate() {
        assert_eq!(server_pool.pool_index, pool);
        assert_eq!((server_pool.set_count, server_pool.set_drive_count), (1, 4));
        assert_eq!(server_pool.default_parity_count, 2, "the parity a node of four drive sets settles on with no storage class configured");
        let held: Vec<String> = held_drives(server_pool, 0).iter().map(|drive| drive.endpoint().string()).collect();
        assert_eq!(held, places(pool, 4), "the set of a pool holds the drives of that pool, in the order of the places");
    }
    assert_eq!(deps.drives.snapshot().len(), 8, "the local drive map of a node that is not distributed is the drives it just opened");
    assert!(deps.drives.get("/data/pool-9/disk-0").is_none(), "the map of such a node is replaced with the drives of its pools");
    ctx.cancel();
}

#[tokio::test]
async fn a_storage_class_the_configuration_refuses_stops_the_boot_before_any_drive_is_read() {
    let ctx = Ctx::background().child();
    let boot = boot_of(&ctx, &[new_format_erasure_v3(1, 4)]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());

    let error = assemble_with_default_parity(&ctx, topology, deps.clone(), refused_storage_class)
        .await
        .err()
        .expect("a node whose storage class is refused starts no pool");
    assert!(error.to_string().contains("Invalid storage class value: Too few sections in EC"), "{error:#}");
    assert!(deps.drives.snapshot().is_empty(), "a node that refuses to start registers no drive");
    ctx.cancel();
}

#[tokio::test]
async fn a_pool_whose_set_is_too_small_for_the_parity_of_the_first_pool_is_refused() {
    let ctx = Ctx::background().child();
    let boot = boot_of(&ctx, &[new_format_erasure_v3(1, 4), new_format_erasure_v3(1, 3)]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());

    let error = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .err()
        .expect("a set of three drives cannot carry the parity a node of four drive sets settled on");
    assert!(error.to_string().contains("parity 2 should be less than or equal to 1"), "{error:#}");
    assert!(error.to_string().contains("for pool(2nd)"), "{error:#}");
    assert!(deps.drives.snapshot().is_empty(), "a node that refuses to start registers no drive");
    ctx.cancel();
}

#[tokio::test]
async fn a_pool_that_brought_a_different_deployment_is_refused() {
    let ctx = Ctx::background().child();
    let first = new_format_erasure_v3(1, 4);
    let second = new_format_erasure_v3(1, 4);
    let boot = boot_of(&ctx, &[first.clone(), second.clone()]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());

    let error = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .err()
        .expect("two pools of two different deployments are not one node");
    let want = format!("all pools must have same deployment ID - expected {}, got {} for pool(2nd)", first.format_meta_v1.id, second.format_meta_v1.id);
    assert!(error.to_string().contains(&want), "{error:#}");
    ctx.cancel();
}

#[tokio::test]
async fn a_pool_whose_drives_are_all_faulty_is_refused_before_its_formats_are_read() {
    let ctx = Ctx::background().child();
    let boot = boot_of(&ctx, &[new_format_erasure_v3(1, 4)]).await;
    let (topology, deps) = (boot.topology, boot.deps.clone());
    for place in places(0, 4) {
        boot.engine.refuse(&place, StorageError::FaultyDisk);
    }

    let error = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .err()
        .expect("a node whose every drive is faulty starts no pool");
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");
    assert!(deps.drives.snapshot().is_empty(), "a node that opened no drive registers none");
    ctx.cancel();
}

#[tokio::test]
async fn a_distributed_node_keeps_the_drives_its_storage_server_registered() {
    let ctx = Ctx::background().child();
    let boot = boot_of(&ctx, &[new_format_erasure_v3(1, 4)]).await;
    let (topology, deps, drives) = (boot.topology, boot.deps.clone(), boot.drives);
    deps.app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    // the storage server of the node has registered a drive for every place of the set it hosts; the drive of
    // place two is one that was replaced and registered again after the boot of the pools opened it
    deps.drives.reset(&[(1, 4)]);
    let mut registered: Vec<Arc<dyn StorageAPI>> = drives.iter().map(|drive| Arc::clone(drive) as Arc<dyn StorageAPI>).collect();
    let mut replacement = TestDrive::new("/data/pool-0/disk-2");
    replacement.endpoint.pool_idx = 0;
    replacement.endpoint.set_idx = 0;
    replacement.endpoint.disk_idx = 2;
    let replacement: Arc<dyn StorageAPI> = Arc::new(replacement);
    registered[2] = replacement.clone();
    for drive in &registered {
        deps.drives.register_endpoint(&drive.endpoint(), drive);
    }
    let other_pool = Arc::new(TestDrive::new("/data/pool-1/disk-0"));
    let other_pool = other_pool as Arc<dyn StorageAPI>;
    deps.drives.register_endpoint(&other_pool.endpoint(), &other_pool);

    let pools = assemble_server_pools(&ctx, topology, deps.clone())
        .await
        .expect("a distributed node boots the pools of the drives it hosts");

    assert_eq!(pools.server_pools.len(), 1);
    let held = held_drives(&pools.server_pools[0], 0);
    let names: Vec<String> = held.iter().map(|drive| drive.endpoint().string()).collect();
    assert_eq!(names, places(0, 4), "every place of the set found a formatted drive");
    assert!(std::ptr::eq(Arc::as_ptr(&held[2]), Arc::as_ptr(&replacement)), "a distributed set reads the drive registered for its place, not the one the boot of the pools opened");
    assert!(deps.drives.get("/data/pool-1/disk-0").is_some(), "a distributed node leaves the local drive map to the servers that register into it");
    ctx.cancel();
}

#[tokio::test]
async fn the_format_of_pools_that_all_carry_it_needs_no_heal() {
    let ctx = Ctx::background().child();
    let (pools, _, _) = two_formatted_pools(&ctx).await;

    let error = pools.heal_format(&ctx, false).await.expect_err("no pool has a drive to format");

    assert!(s3lite_errkit::has(&error, &ErasureError::NoHealRequired), "{error:#}");
    ctx.cancel();
}

#[tokio::test]
async fn a_drive_that_lost_its_format_is_healed_in_its_pool_while_the_other_pool_needs_nothing() {
    let ctx = Ctx::background().child();
    let (pools, drives, deps) = two_formatted_pools(&ctx).await;
    let meta = deps.sys.meta().to_string();
    drives[1].delete(&ctx, meta.clone(), FORMAT_CONFIG_FILE.into(), Default::default()).await.expect("the format of a drive is removed");

    let looked = pools.heal_format(&ctx, true).await.expect("a dry run reports what it would heal");
    assert_eq!(looked.detail, "disk-format");
    assert_eq!((looked.disk_count, looked.set_count), (8, 2), "both pools are counted, the one that needs nothing too");
    assert_eq!(looked.before.drives.len(), 8);
    assert!(drives[1].read_all(&ctx, meta.clone(), FORMAT_CONFIG_FILE.into()).await.is_err(), "a dry run writes no format");

    let healed = pools.heal_format(&ctx, false).await.expect("the drive that lost its format is formatted again");
    assert_eq!((healed.disk_count, healed.set_count), (8, 2));
    assert!(drives[1].read_all(&ctx, meta, FORMAT_CONFIG_FILE.into()).await.is_ok(), "the format of the pool is back on the drive");
    ctx.cancel();
}

#[tokio::test]
async fn a_pool_that_cannot_open_its_drives_adds_nothing_to_the_heal_of_the_others() {
    let ctx = Ctx::background().child();
    let first = new_format_erasure_v3(1, 4);
    let mut second = new_format_erasure_v3(1, 4);
    second.format_meta_v1.id = first.format_meta_v1.id.clone();
    let boot = boot_of(&ctx, &[first, second]).await;
    let (topology, deps, engine) = (boot.topology, boot.deps.clone(), boot.engine.clone());
    let pools = assemble_server_pools(&ctx, topology, deps.clone()).await.expect("two pools of one deployment boot as one node");
    for drive in &boot.drives[..4] {
        engine.refuse(&drive.endpoint.string(), StorageError::DiskNotFound);
    }

    let healed = pools.heal_format(&ctx, false).await.expect("the second pool answers, so the node answers");

    assert_eq!((healed.disk_count, healed.set_count), (4, 1), "only the pool that opened its drives is counted");
    ctx.cancel();
}
