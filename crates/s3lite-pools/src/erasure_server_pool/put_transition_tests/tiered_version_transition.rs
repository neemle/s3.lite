use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_transition_of_a_version_that_is_tiered_already_uploads_nothing_again() {
    let (pools, _) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    let written = write(&pools).await;
    let options = transition_options(&written, TIER_NAME);

    pools.transition_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options.clone()).await.unwrap();
    pools.transition_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.unwrap();

    assert_eq!(tier.uploads().len(), 1, "the second transition found the version tiered and stopped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_single_pool_node_transitions_in_its_only_pool_without_the_pools_lock() {
    let (pools, _) = writable_pools(1, 4);
    let tier = install_tier_services(&pools);
    let written = write(&pools).await;

    pools.transition_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, transition_options(&written, TIER_NAME)).await.unwrap();

    assert_eq!(tier.uploads().len(), 1, "the one pool of the node transitioned the version");
    assert_eq!(info_of(&pools, WRITABLE_OBJECT).await.transitioned_object.status, "complete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transition_the_caller_locked_itself_takes_no_pools_lock_of_the_name() {
    let (pools, _) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    let written = write(&pools).await;

    let lock = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let held = lock.get_lock(&Ctx::background(), &pools.deps.delete_operation_timeout).await.unwrap();
    let options = ObjectOptions { no_lock: true, ..transition_options(&written, TIER_NAME) };
    let transitioned = pools.transition_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await;
    lock.unlock_exclusive(held);

    transitioned.unwrap();
    assert_eq!(tier.uploads().len(), 1, "the caller held the lock, so the pools layer did not take it again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_transition_of_an_unknown_tier_is_refused_before_the_pools_look_for_the_version() {
    let (pools, _) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    let written = write(&pools).await;

    let failure = pools
        .transition_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, transition_options(&written, "glacier"))
        .await
        .unwrap_err();

    assert!(format!("{failure:#}").contains("tier"), "the node answers that the tier is not configured: {failure:#}");
    assert!(tier.uploads().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_calls_that_take_the_lock_of_a_name_end_when_another_writer_holds_it_for_longer_than_they_wait() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools).await;
    let ctx = Ctx::background();
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&ctx, &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(&pools);

    let metadata = pools.put_object_metadata(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { m_time: at(1_700_000_500), ..Default::default() }).await;
    let tags = pools.put_object_tags(&ctx, ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "env=prod", Default::default()).await;
    let transition = pools.transition_object(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, transition_options(&written, TIER_NAME)).await;
    let abandoned = pools.check_abandoned_parts(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, parts_check(true, false, false)).await;

    for (call, answer) in [("metadata", metadata.err()), ("tags", tags.err()), ("transition", transition.err()), ("abandoned parts", abandoned.err())] {
        let error = answer.unwrap_or_else(|| panic!("the {call} call got the lock the other writer holds"));
        assert!(!s3lite_ctx::is_canceled(&error), "the {call} call timed out, the request did not end: {error:#}");
    }
    held.unlock_exclusive(holder);
    assert_eq!(tags_of(&pools).await.tag_set.tags.len(), 0, "no call that was refused wrote its tags");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_a_name_that_two_pools_hold_are_written_to_both_and_the_answer_is_the_first_pools() {
    let (pools, _) = writable_pools(2, 4);
    let options = ObjectOptions { versioned: true, version_id: "33333333-3333-4333-8333-333333333333".into(), ..Default::default() };
    for pool in 0..2 {
        let mut body = body_of(BODY);
        pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options.clone()).await.unwrap();
    }

    let tagged = pools.put_object_tags(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "env=prod", Default::default()).await.unwrap();

    assert_eq!(tagged.user_tags, "env=prod");
    for pool in 0..2 {
        let held = pools.server_pools[pool].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
        assert_eq!(held.user_tags, "env=prod", "pool {pool} carries the tags too");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_version_of_a_pool_that_is_being_decommissioned_is_moved_to_the_pool_that_stays() {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);

    let written = tiered_version_held_by_both_pools(&pools, BODY).await;

    let arrived = pools.server_pools[1].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await.expect("the second pool holds the version");
    assert_eq!(arrived.transitioned_object.tier, TIER_NAME, "the version keeps its tier");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_version_that_stays_in_the_pool_it_is_moved_from_is_refused_as_an_overwrite() {
    let (pools, _) = writable_pools(2, 4);
    let options = ObjectOptions { versioned: true, m_time: at(1_700_000_000), ..Default::default() };
    let mut body = body_of(BODY);
    let written = pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();

    let refused = pools
        .decom_tiered_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), FileInfo { size: written.size, ..Default::default() }, ObjectOptions { data_movement: true, src_pool_idx: 0, versioned: true, version_id: written.version_id.clone(), m_time: written.mod_time, ..Default::default() })
        .await
        .unwrap_err();

    assert!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&refused).is_some(), "the pool that holds the version is the one the move would write to: {refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_and_the_tags_a_caller_writes_under_its_own_lock_of_the_name_wait_for_nobody() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools).await;
    let (held, holder) = hold_the_name(&pools).await;

    let metadata = pools
        .put_object_metadata(
            &Ctx::background(),
            WRITABLE_BUCKET,
            WRITABLE_OBJECT,
            ObjectOptions {
                no_lock: true,
                m_time: at(1_700_000_500),
                eval_metadata_fn: Some(eval_metadata_fn_sync(|info: &mut ObjectInfo, _: Option<Error>| {
                    info.user_defined.insert("retention-note".into(), "keep until 2030".into());
                    (ReplicateDecision::default(), None)
                })),
                ..Default::default()
            },
        )
        .await;
    let tags = pools.put_object_tags(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "env=prod", ObjectOptions { no_lock: true, ..Default::default() }).await;
    held.unlock_exclusive(holder);

    let metadata = metadata.expect("the caller holds the lock, the write does not wait for it");
    assert_eq!(metadata.user_defined.get("retention-note").map(String::as_str), Some("keep until 2030"));
    assert_eq!(tags.expect("the caller holds the lock, the write does not wait for it").user_tags, "env=prod");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_a_name_that_one_of_two_pools_cannot_write_are_refused_with_the_failure_of_that_pool() {
    let (pools, drives) = writable_pools(2, 4);
    for pool in 0..2 {
        let mut body = body_of(BODY);
        let options = ObjectOptions { versioned: true, version_id: "33333333-3333-4333-8333-333333333333".into(), ..Default::default() };
        pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();
    }
    for drive in drives_of(&drives, 1) {
        drive.refuse_metadata_writes(StorageError::DiskFull);
    }

    let failure = pools.put_object_tags(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "env=prod", Default::default()).await.expect_err("the second pool cannot write the tags");

    assert!(s3lite_errkit::find::<_, StorageFull>(&failure).is_some(), "the drives answered that they are full: {failure:#}");
    let second = pools.server_pools[1].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    assert_eq!(second.user_tags, "", "the pool that refused the write carries no tag");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_a_name_no_pool_holds_are_not_read() {
    let (pools, _) = writable_pools(2, 4);

    let failure = ErasureServerPools::get_object_tags(&pools, &Ctx::background(), WRITABLE_BUCKET, "archive/never-written.jpg", Default::default()).await.unwrap_err();

    assert!(is_err_object_not_found(&failure), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_version_moved_under_the_lock_of_the_caller_waits_for_nobody_and_without_it_times_out() {
    let (pools, _) = writable_pools(2, 4);
    let options = ObjectOptions { versioned: true, m_time: at(1_700_000_000), ..Default::default() };
    let mut body = body_of(BODY);
    let written = pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();
    let (held, holder) = hold_the_name(&pools).await;
    let movement = |no_lock: bool| ObjectOptions { no_lock, data_movement: true, src_pool_idx: 0, versioned: true, version_id: written.version_id.clone(), m_time: written.mod_time, ..Default::default() };
    let file_info = || FileInfo { size: written.size, ..Default::default() };

    let waiting = pools.decom_tiered_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), file_info(), movement(false)).await.unwrap_err();
    let holding = pools.decom_tiered_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), file_info(), movement(true)).await.unwrap_err();
    held.unlock_exclusive(holder);

    assert!(!s3lite_ctx::is_canceled(&waiting) && s3lite_errkit::find::<_, DataMovementOverwriteErr>(&waiting).is_none(), "the move timed out on the lock: {waiting:#}");
    assert!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&holding).is_some(), "the caller holds the lock: the move was judged, not delayed: {holding:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_in_maintenance_counts_the_drive_of_another_node_that_heals_and_reports_it_for_vmware() {
    let (pools, drives) = configured_writable_pools(2, 4, |pool, disk, drive| {
        if (pool, disk) == (0, 0) {
            drive.tracker = Some(Default::default());
        }
    });
    let held: std::collections::HashMap<String, Arc<dyn s3lite_ports::ports::storage::StorageAPI>> = drives.iter().skip(1).map(|drive| (drive.endpoint.string(), drive.clone() as Arc<dyn s3lite_ports::ports::storage::StorageAPI>)).collect();
    pools.deps.drives.replace_map(held);

    let report = pools.health(&Ctx::background(), HealthOptions { maintenance: true, deployment_type: "VMWare".into(), no_logging: true, ..Default::default() }).await;

    assert_eq!(report.healing_drives, 1, "the drive this node does not hold is counted, and it is healing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_in_maintenance_with_no_drive_to_heal_reports_none_for_vmware() {
    let (pools, _) = writable_pools(2, 4);

    let report = pools.health(&Ctx::background(), HealthOptions { maintenance: true, deployment_type: "VMWare".into(), no_logging: true, ..Default::default() }).await;

    assert_eq!(report.healing_drives, 0, "no drive of the node heals, so there is nothing to log for the orchestrator of a VMware deployment");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_data_movement_that_carries_no_time_is_refused_before_a_pool_is_chosen_for_the_tiered_version() {
    let (pools, _) = writable_pools(2, 4);

    let refused = pools
        .decom_tiered_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), FileInfo::default(), ObjectOptions { data_movement: true, src_pool_idx: 0, ..Default::default() })
        .await
        .unwrap_err();

    assert!(s3lite_errkit::has(&refused, &RequestError::InvalidArgument), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_version_no_pool_has_room_for_is_not_moved_and_the_node_says_it_is_full() {
    let (pools, _) = configured_writable_pools(2, 4, without_room);

    let refused = pools
        .decom_tiered_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, "archive/tiered.jpg"), FileInfo { size: 1_000, ..Default::default() }, ObjectOptions::default())
        .await
        .unwrap_err();

    assert!(s3lite_errkit::find::<_, StorageFull>(&refused).is_some(), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_version_handed_over_without_a_data_movement_goes_to_the_pool_that_holds_the_name() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools).await;
    let info = info_of(&pools, WRITABLE_OBJECT).await;

    let handed = pools
        .decom_tiered_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), FileInfo { size: info.size, ..Default::default() }, ObjectOptions::default())
        .await;

    handed.expect("no data movement was asked, so no overwrite was judged and the pool took the version");
    assert!(pools.server_pools[1].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.is_err(), "the pool that does not hold the name was not chosen");
}
