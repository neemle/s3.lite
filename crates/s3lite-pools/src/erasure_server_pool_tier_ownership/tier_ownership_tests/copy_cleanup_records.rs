use super::*;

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
