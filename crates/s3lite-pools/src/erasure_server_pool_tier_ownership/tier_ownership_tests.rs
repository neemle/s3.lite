//! The tier ownership of one name over the pools of a node whose drives are all in memory: the remote copies the drives
//! of every pool point at, the drive that holds nothing for the name, the drive whose answer cannot be read or parsed,
//! the caller that is gone, and the cleanup a live reference refuses.
use crate::erasure_server_pool::pool_drive_tests::TestDrive;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::{StoragePath, VersionLoc};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::UpdateMetadataOpts;
use s3lite_types::reloc::xl_consts::ReadOptions;

const BODY: &[u8] = b"the bytes of the object the pools hold";

/// The write of one object through the pools layer, as a client of a non-versioned bucket does it.
async fn write(pools: &ErasureServerPools) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, Default::default()).await.unwrap()
}

/// The node of two pools whose drives are in memory, holding one tiered version of the writable name.
async fn tiered_node() -> Arc<ErasureServerPools> {
    let (pools, _) = writable_pools(2, 4);
    install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    pools
}

/// The remote copy a cleanup is asked to remove.
fn tuple(tier: &str, object: &str, version_id: &str) -> TierRemoteTuple {
    TierRemoteTuple { tier: tier.to_string(), object: object.to_string(), version_id: version_id.to_string() }
}

/// The node whose drives replaced the tiered version with a new write: the drives that held the version hold the
/// entry of the new version and, next to it, the free-version record of the copy the tier still holds.
async fn freed_node() -> (Arc<ErasureServerPools>, Arc<MemoryTier>, Vec<Arc<TestDrive>>) {
    let (pools, drives) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    let written = write(&pools).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    let holding: Vec<_> = drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).collect();
    assert!(!holding.is_empty(), "the transition left the version on a drive");
    for drive in holding {
        drive.record_freed_tier_version(WRITABLE_BUCKET, WRITABLE_OBJECT).expect("the drive records the copy it freed");
    }
    (pools, tier, drives)
}

/// The copy a drive of the freed node recorded as freed.
async fn freed_copy(pools: &ErasureServerPools) -> TierRemoteTuple {
    let history = history_of(pools, &Ctx::background()).await;
    assert!(!history.free.is_empty(), "the drives of the freed node record a freed copy");
    history.free[0].tuple.clone()
}

/// The history of the writable name over every drive of every pool.
async fn history_of(pools: &ErasureServerPools, ctx: &Ctx) -> TierHistory {
    pools.read_tier_history(ctx, WRITABLE_BUCKET, WRITABLE_OBJECT).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tier_history_of_a_version_whose_content_never_left_names_no_remote_copy() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools).await;

    let history = history_of(&pools, &Ctx::background()).await;

    assert!(history.live_tuples.is_empty(), "a version that was never transitioned points at no remote copy: {:?}", history.live_tuples);
    assert!(history.free.is_empty(), "nothing of this version was ever freed: {} records", history.free.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tier_history_of_a_name_no_drive_holds_is_empty() {
    let (pools, _) = writable_pools(2, 4);

    let history = pools.read_tier_history(&Ctx::background(), WRITABLE_BUCKET, "a-name-nothing-wrote").await.unwrap();

    assert!(history.live_tuples.is_empty() && history.free.is_empty(), "a drive that holds no metadata of the name has no tier evidence: {} live, {} free", history.live_tuples.len(), history.free.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tier_history_of_a_tiered_version_names_the_remote_copy_its_drives_point_at() {
    let pools = tiered_node().await;

    let history = history_of(&pools, &Ctx::background()).await;

    assert!(!history.live_tuples.is_empty(), "the drives of the pool that holds the version name the copy the transition uploaded");
    for live in &history.live_tuples {
        assert_eq!((live.tier.as_str(), live.version_id.as_str()), (TIER_NAME, REMOTE_VERSION), "every drive that holds the version names the same tier and the same remote version");
        assert!(!live.object.is_empty(), "the name the tier keeps the bytes under is carried with the tuple");
    }
    assert!(history.free.is_empty(), "the tiered version is still a version of the name, not a copy that was freed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_remote_copy_a_version_still_points_at_is_not_free_to_clean() {
    let pools = tiered_node().await;
    let live = history_of(&pools, &Ctx::background()).await.live_tuples[0].clone();

    let (referenced, free) = pools.tier_ownership(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, live.clone()).await.unwrap();

    assert!(referenced, "the drives still name {live:?} as the copy of the version");
    assert!(free.is_empty(), "no drive has freed that copy yet");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_another_tier_is_not_the_one_the_drives_point_at() {
    let pools = tiered_node().await;
    let live = history_of(&pools, &Ctx::background()).await.live_tuples[0].clone();

    let (referenced, free) = pools
        .tier_ownership(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple("cold-storage", &live.object, &live.version_id))
        .await
        .unwrap();

    assert!(!referenced, "the version names its copy in {TIER_NAME}, not the one of another tier");
    assert!(free.is_empty(), "nothing was freed of this name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_names_a_transition_without_naming_the_copy_keeps_every_copy_referenced() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools).await;
    let holding: Vec<_> = drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).collect();
    assert!(!holding.is_empty(), "the write left the metadata of the version on a drive");
    // The record a drive is left with when a transition was recorded on it without its tier fields: the entry of
    // the version exactly as the drive holds it, with a transition status and no tier, no remote name, no remote
    // version. xl.meta keeps those four fields as four separate keys, so a drive can hold only some of them.
    let path = StoragePath::new(WRITABLE_BUCKET.to_string(), WRITABLE_OBJECT.to_string());
    let loc = VersionLoc { origvolume: WRITABLE_BUCKET.to_string(), path: path.clone(), version_id: String::new() };
    let mut half_started = holding[0].read_version(&Ctx::background(), loc, ReadOptions::default()).await.unwrap();
    half_started.transition_status = "pending".to_string();
    half_started.transition_tier.clear();
    half_started.transitioned_obj_name.clear();
    half_started.transition_version_id.clear();
    for drive in holding {
        drive.update_metadata(&Ctx::background(), path.clone(), half_started.clone(), UpdateMetadataOpts::default()).await.unwrap();
    }

    let (referenced, free) = pools
        .tier_ownership(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, "somewhere-else", "remote-version-2"))
        .await
        .unwrap();

    assert!(referenced, "an entry that names no copy cannot prove that another copy is unreferenced");
    assert!(free.is_empty(), "an entry that is not free is not a cleanup record");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_cannot_answer_for_the_name_makes_the_history_unavailable() {
    let (pools, _) = configured_writable_pools(2, 4, |_, disk, drive| {
        if disk == 0 {
            drive.raw_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::FaultyDisk));
        }
    });
    write(&pools).await;

    let Err(error) = pools.read_tier_history(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await else {
        panic!("a drive that refuses to answer for the name leaves the ownership of it unknown");
    };

    let text = error.to_string();
    assert!(text.contains("tier ownership history is unavailable"), "a drive that fails the read of the metadata is not an absent copy: {text}");
    assert!(text.contains(WRITABLE_OBJECT), "the history names the object it could not read: {text}");
    assert!(text.contains("faulty") || text.contains("FaultyDisk"), "the failure of the drive is carried with the answer: {text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn metadata_a_drive_cannot_parse_makes_the_history_unavailable() {
    let (pools, _) = configured_writable_pools(2, 4, |_, disk, drive| {
        if disk == 0 {
            drive.corrupt_object_metadata = vec![(WRITABLE_BUCKET.to_string(), WRITABLE_OBJECT.to_string())];
        }
    });
    write(&pools).await;

    let Err(error) = pools.read_tier_history(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await else {
        panic!("metadata that is not xl.meta leaves the ownership of the name unknown");
    };

    assert!(error.to_string().contains("tier ownership history is unavailable"), "metadata that is not xl.meta makes the ownership of the name unknown: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_history_scan_of_a_caller_that_is_gone_stops_after_the_first_pool() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools).await;
    let ctx = Ctx::background();
    ctx.cancel();

    let Err(error) = pools.read_tier_history(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT).await else {
        panic!("a caller that is gone does not get a tier history");
    };

    assert_eq!(error.to_string(), "context canceled", "the scan gives up on the pool it has read, without a tier answer: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleanup_of_a_copy_no_drive_freed_succeeds_without_touching_the_tier() {
    let (pools, _) = writable_pools(2, 4);
    let tier = install_tier_services(&pools);
    write(&pools).await;

    pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, "somewhere-else", "remote-version-1")).await.unwrap();

    assert!(tier.uploads().is_empty(), "a cleanup with no record of its own removes nothing from the tier");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleanup_of_a_copy_the_drives_still_point_at_is_refused() {
    let pools = tiered_node().await;
    let live = history_of(&pools, &Ctx::background()).await.live_tuples[0].clone();

    let error = pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, live.clone()).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &TierOwnershipError::TierStillReferenced), "the version still names {live:?} as its copy: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_history_of_a_name_whose_tiered_version_was_replaced_keeps_the_freed_copy_and_no_live_one() {
    let (pools, _, _) = freed_node().await;

    let history = history_of(&pools, &Ctx::background()).await;

    assert!(history.live_tuples.is_empty(), "no entry of the name points at a remote copy any more: {:?}", history.live_tuples);
    assert!(!history.free.is_empty(), "the drives that freed the copy of the version keep a record of it");
    for record in &history.free {
        assert_eq!((record.tuple.tier.as_str(), record.tuple.version_id.as_str()), (TIER_NAME, REMOTE_VERSION), "the record names the tier and the revision the transition uploaded");
        assert!(!record.tuple.object.is_empty(), "the record names the copy the tier keeps the bytes under");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_a_freed_copy_takes_it_from_the_tier_and_the_record_of_it_from_the_drives() {
    let (pools, tier, _) = freed_node().await;
    let freed = freed_copy(&pools).await;

    pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, freed.clone()).await.unwrap();

    assert_eq!(tier.removals(), vec![(freed.object.clone(), REMOTE_VERSION.to_string())], "the tier lost exactly the copy the records named");
    assert!(tier.uploads().is_empty(), "the tier holds no copy of the name any more");
    let history = history_of(&pools, &Ctx::background()).await;
    assert!(history.free.is_empty(), "the drives no longer record a copy they freed: {} records", history.free.len());
    assert!(history.live_tuples.is_empty(), "no entry of the name points at a remote copy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_cleanup_of_a_copy_that_is_already_freed_removes_nothing_from_the_tier() {
    let (pools, tier, _) = freed_node().await;
    let freed = freed_copy(&pools).await;
    pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, freed.clone()).await.unwrap();

    pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, freed).await.unwrap();

    assert_eq!(tier.removals().len(), 1, "an old queued sweeper does not remove the copy a second time");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_freed_copy_the_tier_no_longer_holds_is_still_cleaned_from_the_drives() {
    let (pools, tier, _) = freed_node().await;
    let freed = freed_copy(&pools).await;
    tier.remove_entries(&freed.object, RemoteVersionID(freed.version_id.clone())).await.unwrap();
    assert_eq!(tier.removals().len(), 1, "the tier held the copy until it was given up by hand");

    pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, freed.clone()).await.unwrap();

    assert_eq!(tier.removals().len(), 1, "the cleanup had nothing left to take from the tier and still answered success");
    assert!(history_of(&pools, &Ctx::background()).await.free.is_empty(), "a copy the tier already lost is still cleaned of the drives that recorded it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleanup_of_a_copy_another_record_names_is_not_a_removal_of_this_one() {
    let (pools, tier, _) = freed_node().await;
    let freed = freed_copy(&pools).await;

    pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, &freed.object, "remote-revision-2")).await.unwrap();

    assert!(tier.removals().is_empty(), "the drives freed a revision-1 copy, so a queue entry for revision-2 of the same name removes nothing");
    assert_eq!(tier.uploads().len(), 1, "the copy the drives point at stays in the tier");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tier_that_refuses_to_give_a_copy_up_keeps_the_record_on_the_drives() {
    let (pools, tier, _) = freed_node().await;
    let freed = freed_copy(&pools).await;
    tier.refuse_removals();

    let Err(error) = pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, freed.clone()).await else {
        panic!("a tier that will not give the copy up is a failure of the cleanup");
    };

    assert!(error.to_string().contains("refuses to give a copy up"), "the answer of the tier is what the cleanup returns: {error:#}");
    assert!(tier.removals().is_empty(), "the tier kept the copy");
    assert!(!history_of(&pools, &Ctx::background()).await.free.is_empty(), "the record of the copy stays on the drives as the point to retry from");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_refuses_to_lose_the_record_of_a_freed_copy_keeps_the_cleanup_retryable() {
    let (pools, tier, drives) = freed_node().await;
    let freed = freed_copy(&pools).await;
    for drive in drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)) {
        drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
    }

    let Err(error) = pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, freed.clone()).await else {
        panic!("a drive that will not give up its record is a failure of the cleanup");
    };

    let text = error.to_string();
    assert!(text.contains("faulty") || text.contains("FaultyDisk"), "the failure of the drive is what the cleanup answers: {text}");
    assert_eq!(tier.removals().len(), 1, "the copy left the tier before the record of it failed to leave the drive");
    assert!(!history_of(&pools, &Ctx::background()).await.free.is_empty(), "the record that could not be removed stays as the point to retry from");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_no_longer_holds_the_record_of_a_freed_copy_is_not_a_failure_of_the_cleanup() {
    let (pools, tier, drives) = freed_node().await;
    let freed = freed_copy(&pools).await;
    for (index, drive) in drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).enumerate() {
        drive.delete_failures.lock().push_back(if index % 2 == 0 { StorageError::FileNotFound } else { StorageError::FileVersionNotFound });
    }

    pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, freed.clone()).await.unwrap();

    assert_eq!(tier.removals().len(), 1, "the copy left the tier once, whatever the drives answered afterwards");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_no_reader_decodes_makes_the_history_unavailable() {
    let (pools, drives) = writable_pools(2, 4);
    let undecodable = XlMetaV2ShallowVersion { header: XlMetaV2VersionHeader { version_id: [7; 16], mod_time: 1_700_000_000_000_000_000, type_: OBJECT_TYPE, ..Default::default() }, meta: b"no version body".to_vec() };
    let record = XlMetaV2 { versions: vec![undecodable], ..Default::default() }.append_to(Vec::new()).expect("a record of one version is a record");
    drives[0].hold_xl_meta(WRITABLE_BUCKET, WRITABLE_OBJECT, record);

    let Err(error) = pools.read_tier_history(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await else {
        panic!("a version that cannot be read leaves the ownership of the name unknown");
    };

    assert!(error.to_string().contains("tier ownership history is unavailable"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_has_no_volume_for_the_bucket_holds_no_tier_evidence() {
    let (pools, drives) = configured_writable_pools(2, 4, |_, _, drive| drive.strict_volumes = true);
    write(&pools).await;
    let empty = drives.iter().find(|drive| !drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).expect("one pool holds no copy");
    empty.delete_vol(&Ctx::background(), WRITABLE_BUCKET.into(), true).await.expect("the drive loses the volume of the bucket");

    let history = history_of(&pools, &Ctx::background()).await;

    assert!(history.live_tuples.is_empty() && history.free.is_empty(), "the object was never tiered, and the drive without the volume is no failure");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleanup_whose_remote_copy_is_named_by_no_tier_and_no_object_is_not_trusted_to_delete_anything() {
    let (pools, drives) = writable_pools(2, 4);
    install_tier_services(&pools);
    write(&pools).await;
    let holding: Vec<_> = drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).collect();
    // A transition that completed on the drives without its tier fields, and was then replaced by a write: the drives
    // keep a freed copy that names neither a tier nor a remote object.
    let path = StoragePath::new(WRITABLE_BUCKET.to_string(), WRITABLE_OBJECT.to_string());
    let loc = VersionLoc { origvolume: WRITABLE_BUCKET.to_string(), path: path.clone(), version_id: String::new() };
    let mut nameless = holding[0].read_version(&Ctx::background(), loc, ReadOptions::default()).await.unwrap();
    nameless.transition_status = "complete".to_string();
    nameless.transition_tier.clear();
    nameless.transitioned_obj_name.clear();
    nameless.transition_version_id.clear();
    for drive in &holding {
        drive.update_metadata(&Ctx::background(), path.clone(), nameless.clone(), UpdateMetadataOpts::default()).await.unwrap();
        drive.record_freed_tier_version(WRITABLE_BUCKET, WRITABLE_OBJECT).expect("the drive records the copy it freed");
    }
    assert_eq!(history_of(&pools, &Ctx::background()).await.free[0].tuple, tuple("", "", ""), "the freed copy names no tier and no object");

    let error = pools.delete_tier_tuple_locked(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple("", "", "")).await.expect_err("a record that names no remote copy cannot say what to delete");

    assert!(error.to_string().contains("tier ownership history is unavailable"), "{error:#}");
}

/// The node whose drives name a transition that completed with some of its tier fields cleared, and replaced by a write.
async fn half_named_freed_node(keep_tier: bool) -> Arc<ErasureServerPools> {
    let (pools, drives) = writable_pools(2, 4);
    install_tier_services(&pools);
    write(&pools).await;
    let holding: Vec<_> = drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).collect();
    let path = StoragePath::new(WRITABLE_BUCKET.to_string(), WRITABLE_OBJECT.to_string());
    let loc = VersionLoc { origvolume: WRITABLE_BUCKET.to_string(), path: path.clone(), version_id: String::new() };
    let mut half_named = holding[0].read_version(&Ctx::background(), loc, ReadOptions::default()).await.unwrap();
    half_named.transition_status = "complete".to_string();
    half_named.transition_tier = if keep_tier { TIER_NAME.to_string() } else { String::new() };
    half_named.transitioned_obj_name.clear();
    half_named.transition_version_id.clear();
    for drive in &holding {
        drive.update_metadata(&Ctx::background(), path.clone(), half_named.clone(), UpdateMetadataOpts::default()).await.unwrap();
        drive.record_freed_tier_version(WRITABLE_BUCKET, WRITABLE_OBJECT).expect("the drive records the copy it freed");
    }
    pools
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_of_another_object_or_another_remote_version_is_not_the_one_the_drives_point_at() {
    let pools = tiered_node().await;
    let live = history_of(&pools, &Ctx::background()).await.live_tuples[0].clone();

    let (other_object, _) = pools.tier_ownership(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, "another-object", &live.version_id)).await.unwrap();
    let (other_version, _) = pools.tier_ownership(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, &live.object, "another-remote-version")).await.unwrap();
    let (no_version, _) = pools.tier_ownership(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, &live.object, "")).await.unwrap();

    assert!(!other_object, "the version names {} in the tier, not another object", live.object);
    assert!(!other_version, "the version names {} in the tier, not another remote version", live.version_id);
    assert!(no_version, "a copy that names no remote version cannot be told apart from the one the drives point at");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_names_the_copy_without_its_remote_version_keeps_the_copy_of_any_version_referenced() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools).await;
    let holding: Vec<_> = drives.iter().filter(|drive| drive.holds_object(WRITABLE_BUCKET, WRITABLE_OBJECT)).collect();
    let path = StoragePath::new(WRITABLE_BUCKET.to_string(), WRITABLE_OBJECT.to_string());
    let loc = VersionLoc { origvolume: WRITABLE_BUCKET.to_string(), path: path.clone(), version_id: String::new() };
    let mut no_version = holding[0].read_version(&Ctx::background(), loc, ReadOptions::default()).await.unwrap();
    no_version.transition_status = "pending".to_string();
    no_version.transition_tier = TIER_NAME.to_string();
    no_version.transitioned_obj_name = "the-remote-object".to_string();
    no_version.transition_version_id.clear();
    for drive in holding {
        drive.update_metadata(&Ctx::background(), path.clone(), no_version.clone(), UpdateMetadataOpts::default()).await.unwrap();
    }

    let (referenced, _) = pools.tier_ownership(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, "the-remote-object", "remote-version-9")).await.unwrap();

    assert!(referenced, "an entry that names no remote version cannot prove the copy of a version unreferenced");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleanup_of_a_freed_copy_that_names_a_tier_and_no_object_is_not_trusted_to_delete_anything() {
    let pools = half_named_freed_node(true).await;

    let error = pools.delete_tier_tuple_locked(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, "", "")).await.expect_err("a record that names no remote object cannot say what to delete");

    assert!(error.to_string().contains("tier ownership history is unavailable"), "{error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tier_whose_bucket_lost_the_version_of_a_freed_copy_still_has_the_record_cleaned_from_the_drives() {
    let (pools, tier, _) = freed_node().await;
    let freed = freed_copy(&pools).await;
    tier.lose_versions();

    pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, freed).await.expect("a version the tier no longer has is a copy that is gone");

    assert!(history_of(&pools, &Ctx::background()).await.free.is_empty(), "the record of the copy is cleaned");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_ownership_of_a_copy_whose_history_cannot_be_read_is_unavailable_and_so_is_its_cleanup() {
    let (pools, _) = configured_writable_pools(2, 4, |_, disk, drive| {
        if disk == 0 {
            drive.raw_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::FaultyDisk));
        }
    });
    write(&pools).await;
    let ctx = Ctx::background();

    let owned = pools.tier_ownership(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, "any", "any")).await.err().expect("the history is unknown");
    let cleaned = pools.delete_tier_tuple_locked(&ctx, WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, "any", "any")).await.err().expect("the history is unknown");

    for error in [owned, cleaned] {
        assert!(error.to_string().contains("tier ownership history is unavailable"), "{error:#}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleanup_of_a_name_whose_lock_stays_held_longer_than_it_waits_gives_up() {
    let (pools, _) = writable_pools(2, 4);
    pools.deps.delete_operation_timeout.timeout.store(100_000_000, std::sync::atomic::Ordering::SeqCst);
    let encoded = encode_dir_object(WRITABLE_OBJECT);
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, &encoded);
    let held = lock.get_lock(&Ctx::background(), &pools.deps.delete_operation_timeout).await.expect("the lock is free");

    let refusal = pools.delete_tier_tuple(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, tuple(TIER_NAME, "any", "any")).await.expect_err("the name is held");
    lock.unlock_exclusive(held);

    assert!(refusal.to_string().contains("timed out"), "{refusal:#}");
}
