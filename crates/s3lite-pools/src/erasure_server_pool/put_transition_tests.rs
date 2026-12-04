//! The calls of a client that the pools layer answers itself: the health of every set of every
//! pool, the metadata and the tags of an object that already exists, the tier transition of a
//! version, the abandoned parts of a name and the tiered object a decommissioning moves.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::erasure_server_pool::HealthOptions;
use crate::s3_client::pkg::tags;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::Arc;

const BODY: &[u8] = b"the bytes of the object the pools hold";

/// The write of one object through the pools layer, as a client of a non-versioned bucket does it.
async fn write(pools: &ErasureServerPools) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap()
}

/// The heal options of an administrator: whether the check may remove, whether it only looks, and
/// whether the caller already holds the lock of the name.
fn parts_check(remove: bool, dry_run: bool, no_lock: bool) -> admin_types::HealOpts {
    admin_types::HealOpts { remove, dry_run, no_lock, ..Default::default() }
}

/// How many names one drive was asked to clean of abandoned data.
fn cleaned_on(drive: &TestDrive) -> Vec<(String, String)> {
    drive.abandoned_cleanups.lock().clone()
}

fn cleaned_count(drives: &[Arc<TestDrive>]) -> usize {
    drives.iter().map(|drive| drive.abandoned_cleanups.lock().len()).sum()
}

/// The modification time a caller of a metadata write brings with it.
fn at(secs: i64) -> s3lite_time::Timestamp {
    s3lite_time::Timestamp::from_secs_nanos(secs, 0)
}

/// The tags of the object as the pools layer answers them for a client.
async fn tags_of(pools: &ErasureServerPools) -> tags::Tags {
    ErasureServerPools::get_object_tags(pools, &Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap()
}

fn drives_of(drives: &[Arc<TestDrive>], pool: usize) -> &[Arc<TestDrive>] {
    &drives[pool * 4..pool * 4 + 4]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_health_of_a_node_reports_the_quorum_of_every_set_of_every_pool() {
    let (pools, _) = writable_pools(2, 4);

    let report = pools.health(&Ctx::background(), HealthOptions::default()).await;

    assert!(report.using_defaults, "the node loaded no storage class, so it reports the parity its pools were built with");
    assert_eq!((report.read_quorum, report.write_quorum), (2, 3), "four drives with two of parity read with two and write with three, because data and parity are equal");
    assert_eq!(report.es_health.len(), 2, "one entry for the one set of each of the two pools");
    for entry in report.es_health.iter() {
        assert_eq!((entry.healthy_drives, entry.healing_drives), (4, 0), "every drive of the set answered");
        assert!((entry.healthy, entry.healthy_read) == (true, true), "the set holds both quorums");
        assert!(!entry.maintenance, "the caller asked for the ordinary health");
    }
    assert!((report.healthy, report.healthy_read) == (true, true), "the node serves reads and writes");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_health_of_a_node_in_maintenance_counts_none_of_the_drives_it_holds() {
    let (pools, _) = writable_pools(2, 4);

    let report = pools.health(&Ctx::background(), HealthOptions { maintenance: true, no_logging: true, ..Default::default() }).await;

    assert_eq!(report.es_health.len(), 2, "the sets are still reported, so the orchestrator sees what this node would lose");
    assert!(report.es_health.iter().all(|entry| entry.healthy_drives == 0 && entry.maintenance), "the drives this node holds are not counted while it is maintained");
    assert!((report.healthy, report.healthy_read) == (false, false), "a node that counts no drive cannot claim a quorum");
    assert_eq!(report.healing_drives, 0, "nothing was left to heal once the local drives were set aside");
}

#[test]
fn the_drives_a_set_counts_are_the_placed_ones_that_answer_ok() {
    let (pools, drives) = writable_pools(2, 4);
    let placed = |pool: i64, disk: i64, state: &str, healing: bool| admin_types::Disk {
        endpoint: format!("/data/pool-{pool}/disk-{disk}"),
        state: state.into(),
        healing,
        pool_index: pool,
        set_index: 0,
        disk_index: disk,
        ..Default::default()
    };
    let disks = vec![
        placed(0, 0, admin_types::DRIVE_STATE_OK, false),
        placed(0, 1, admin_types::DRIVE_STATE_OK, true),
        placed(0, 2, admin_types::DRIVE_STATE_OFFLINE, false),
        admin_types::Disk { endpoint: "/data/pool-0/disk-3".into(), state: admin_types::DRIVE_STATE_OK.into(), pool_index: -1, set_index: -1, ..Default::default() },
        placed(1, 0, admin_types::DRIVE_STATE_OK, false),
    ];

    let (sets, healing) = pools.count_set_drives(&disks, false);

    assert_eq!((sets.len(), sets[0].len(), sets[1].len()), (2, 1, 1), "one entry per set of every pool, even the sets no drive was counted in");
    assert_eq!((sets[0][0].online, sets[0][0].healing), (2, 1), "the offline drive and the drive without a set are not counted; the healing one is counted and tallied");
    assert_eq!((sets[1][0].online, sets[1][0].healing), (1, 0), "the second pool holds its own set");
    assert_eq!(healing, 1, "the node has one drive to heal");

    let held = admin_types::Disk { endpoint: drives[0].endpoint.string(), state: admin_types::DRIVE_STATE_OK.into(), pool_index: 0, set_index: 0, ..Default::default() };
    let remote = admin_types::Disk { endpoint: "http://other-node:9000/data/pool-1/disk-0".into(), state: admin_types::DRIVE_STATE_OK.into(), pool_index: 1, set_index: 0, disk_index: 0, ..Default::default() };
    let (maintained, _) = pools.count_set_drives(&[held, remote], true);
    assert_eq!((maintained[0][0].online, maintained[1][0].online), (0, 1), "in maintenance the drives this node holds are set aside, a drive it does not hold is counted as usual");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_of_an_object_is_replaced_in_the_pool_that_holds_its_copy() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools).await;

    let updated = pools
        .put_object_metadata(
            &Ctx::background(),
            WRITABLE_BUCKET,
            WRITABLE_OBJECT,
            ObjectOptions {
                m_time: at(1_700_000_500),
                eval_metadata_fn: Some(eval_metadata_fn_sync(|info: &mut ObjectInfo, _: Option<Error>| {
                    info.user_defined.insert("retention-note".into(), "keep until 2030".into());
                    (ReplicateDecision::default(), None)
                })),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(updated.user_defined.get("retention-note").map(String::as_str), Some("keep until 2030"), "the callback of the caller wrote the metadata it was handed");
    let read = pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    assert_eq!(read.user_defined.get("retention-note").map(String::as_str), Some("keep until 2030"), "the pool that holds the copy kept the new metadata for the next read");
    assert_eq!(read.e_tag, updated.e_tag, "replacing the metadata left the content of the object alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_of_an_object_of_a_single_pool_node_is_replaced_by_that_pool() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;

    let updated = pools
        .put_object_metadata(
            &Ctx::background(),
            WRITABLE_BUCKET,
            WRITABLE_OBJECT,
            ObjectOptions {
                m_time: at(1_700_000_500),
                eval_metadata_fn: Some(eval_metadata_fn_sync(|info: &mut ObjectInfo, _: Option<Error>| {
                    info.user_defined.insert("tier".into(), "cold".into());
                    (ReplicateDecision::default(), None)
                })),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(updated.user_defined.get("tier").map(String::as_str), Some("cold"), "the one pool of the node is asked directly, without the pools lock");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_an_object_are_written_to_the_pool_that_holds_its_copy() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools).await;

    let tagged = pools
        .put_object_tags(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "env=prod", Default::default())
        .await
        .unwrap();
    let read = tags_of(&pools).await;

    assert_eq!(read.string(), "env=prod", "the tags the caller wrote are the tags the next read answers");
    assert_eq!(tagged.user_tags, "env=prod", "the write itself answers them");

    let cleared = pools.delete_object_tags(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    assert_eq!(cleared.user_tags, "", "deleting the tags writes the empty set over them");
    assert_eq!(tags_of(&pools).await.tag_set.tags.len(), 0, "the object carries no tag any more");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_an_object_of_a_single_pool_node_are_read_from_that_pool() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;

    pools.put_object_tags(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "team=core", Default::default()).await.unwrap();

    let read = tags_of(&pools).await;
    assert_eq!(read.string(), "team=core", "the one pool is asked for the write and for the read without the pools lock");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tag_revision_a_caller_brings_is_moved_past_the_revision_the_pool_holds() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools).await;
    let key = tagging_timestamp_key();
    let older = "2023-11-14T22:13:20.000000000Z".to_string();
    let newer = "2023-11-15T09:00:00.000000000Z".to_string();

    let first = pools
        .put_object_tags(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "env=prod", ObjectOptions { user_defined: [(key.clone(), newer.clone())].into(), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(first.user_defined.get(&key).map(String::as_str), Some(newer.as_str()), "the first revision of the tags is the one the caller brought");

    let second = pools
        .put_object_tags(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "env=dev", ObjectOptions { user_defined: [(key.clone(), older.clone())].into(), ..Default::default() })
        .await
        .unwrap();

    let kept = second.user_defined.get(&key).cloned().unwrap_or_default();
    assert!(kept > newer, "a tag write that brings an older revision is stamped just past the revision the pool already holds: {kept}");
    assert_eq!(tags_of(&pools).await.string(), "env=dev", "the tags of the later request win even though its revision was older");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tags_of_a_name_no_pool_holds_are_written_nowhere() {
    let (pools, drives) = writable_pools(2, 4);

    let failure = pools
        .put_object_tags(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, "archive/never-written.jpg"), "env=prod", Default::default())
        .await
        .unwrap_err();

    assert!(is_err_object_not_found(&failure), "the tags of an absent name cannot be replaced: {failure:#}");
    assert!(drives.iter().all(|drive| cleaned_on(drive).is_empty()), "no drive was touched for a name no pool holds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_abandoned_parts_of_a_name_are_cleaned_on_every_drive_under_the_lock_of_that_name() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools).await;

    pools.check_abandoned_parts(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, parts_check(true, false, false)).await.unwrap();

    assert_eq!(cleaned_count(&drives), 8, "every drive of every pool was asked once for the name");
    assert!(drives.iter().all(|drive| cleaned_on(drive) == vec![(WRITABLE_BUCKET.to_string(), WRITABLE_OBJECT.to_string())]), "each drive was asked for exactly this name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_check_of_abandoned_parts_that_only_looks_asks_no_drive() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools).await;

    for options in [parts_check(false, false, false), parts_check(true, true, false)] {
        pools.check_abandoned_parts(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, options).await.unwrap();
    }

    assert_eq!(cleaned_count(&drives), 0, "a check that removes nothing, and a removal the caller asked to rehearse, both leave every drive alone");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_that_is_being_decommissioned_is_not_asked_about_abandoned_parts() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools).await;
    let mut meta = pools.pool_meta.read().clone();
    meta.dont_save = true;
    while meta.pools.len() < 2 {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[1].decommission = Some(PoolDecommissionInfo { start_size: 400, ..Default::default() });
    *pools.pool_meta.write() = meta;

    pools.check_abandoned_parts(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, parts_check(true, false, true)).await.unwrap();

    assert_eq!(cleaned_count(&drives), 4, "only the drives of the pool that is not suspended were asked");
    assert!(drives_of(&drives, 1).iter().all(|drive| cleaned_on(drive).is_empty()), "the suspended pool answers nothing at all");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_abandoned_parts_of_a_name_of_a_single_pool_node_are_cleaned_by_that_pool() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools).await;

    pools.check_abandoned_parts(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, parts_check(true, false, false)).await.unwrap();

    assert_eq!(cleaned_count(&drives), 4, "the one pool was asked without the pools lock");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tiered_object_is_not_moved_on_a_node_with_a_single_pool() {
    let (pools, _) = writable_pools(1, 4);
    write(&pools).await;

    let failure = pools
        .decom_tiered_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), FileInfo::default(), ObjectOptions { data_movement: true, src_pool_idx: 0, ..Default::default() })
        .await
        .unwrap_err();

    assert!(format!("{failure}").contains("decommissioning"), "a node with one pool has nowhere to move the version to: {failure}");
}

/// The info the pools layer answers for a name.
async fn info_of(pools: &ErasureServerPools, object: &str) -> ObjectInfo {
    pools.get_object_info(&Ctx::background(), WRITABLE_BUCKET, object, Default::default()).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_transition_of_a_version_uploads_its_bytes_and_leaves_the_version_tiered_on_the_drives() {
    let (pools, _) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    let written = write(&pools).await;

    pools.transition_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, transition_options(&written, TIER_NAME)).await.unwrap();

    let uploads = tier.uploads();
    let [uploaded] = uploads.as_slice() else { panic!("the transition uploaded the object exactly once") };
    assert_eq!(uploaded.bytes, BODY, "the tier received the bytes the client wrote");
    assert_eq!(uploaded.name, WRITABLE_OBJECT, "the transition kept the name of the object beside the bytes");
    let info = info_of(&pools, WRITABLE_OBJECT).await;
    assert_eq!((info.transitioned_object.status.as_str(), info.transitioned_object.tier.as_str(), info.transitioned_object.version_id.as_str()), ("complete", TIER_NAME, REMOTE_VERSION), "the version on the drives says its content is on the tier");
    assert_eq!((info.name.as_str(), info.size, info.mod_time), (WRITABLE_OBJECT, BODY.len() as i64, written.mod_time), "the version stays the same version: only its content moved");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_transition_of_a_name_no_pool_holds_is_refused_before_any_tier_is_chosen() {
    let (pools, _) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);

    let failure = pools
        .transition_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, transition_options(&ObjectInfo { e_tag: "etag-of-a-version-that-is-not-there".into(), ..Default::default() }, TIER_NAME))
        .await
        .unwrap_err();

    assert!(is_err_object_not_found(&failure), "the pools answer the absence of the name, not a tier failure: {failure:#}");
    assert!(tier.uploads().is_empty(), "nothing was uploaded for a version that does not exist");
}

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


/// The node, with every request that takes the lock of the name given 100 ms to get it.
fn impatient(pools: &ErasureServerPools) {
    let short = std::time::Duration::from_millis(100).as_nanos() as i64;
    pools.deps.operation_timeout.timeout.store(short, std::sync::atomic::Ordering::SeqCst);
    pools.deps.delete_operation_timeout.timeout.store(short, std::sync::atomic::Ordering::SeqCst);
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
    let options = ObjectOptions { versioned: true, m_time: at(1_700_000_000), ..Default::default() };
    let mut body = body_of(BODY);
    let written = pools.server_pools[0].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.unwrap();
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    let tiered = pools.server_pools[0].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await.unwrap();
    let file_info = FileInfo {
        volume: WRITABLE_BUCKET.into(),
        name: WRITABLE_OBJECT.into(),
        version_id: written.version_id.clone(),
        mod_time: written.mod_time,
        size: written.size,
        transition_status: tiered.transitioned_object.status.clone(),
        transition_tier: tiered.transitioned_object.tier.clone(),
        transitioned_obj_name: tiered.transitioned_object.name.clone(),
        transition_version_id: tiered.transitioned_object.version_id.clone(),
        ..Default::default()
    };
    let mut meta = pools.pool_meta.read().clone();
    meta.dont_save = true;
    while meta.pools.len() < 2 {
        meta.pools.push(PoolStatus::default());
    }
    meta.pools[0].decommission = Some(PoolDecommissionInfo { start_size: 400, ..Default::default() });
    *pools.pool_meta.write() = meta;

    let moved = pools
        .decom_tiered_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), file_info, ObjectOptions { data_movement: true, src_pool_idx: 0, versioned: true, version_id: written.version_id.clone(), m_time: written.mod_time, ..Default::default() })
        .await;

    moved.expect("the version moves to the pool that stays");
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

/// The caller holds the lock of the name, the others wait for it for a short while only.
async fn hold_the_name(pools: &ErasureServerPools) -> (Arc<dyn RWLocker>, LockContext) {
    let held = pools.new_ns_lock(WRITABLE_BUCKET, &[WRITABLE_OBJECT]);
    let holder = held.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("nobody holds the name yet");
    impatient(pools);
    (held, holder)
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

fn without_room(_pool: usize, _disk: usize, drive: &mut TestDrive) {
    drive.total_space = 0;
    drive.free_space = 0;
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
