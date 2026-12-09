use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_pool_that_holds_the_name_gives_a_copy_ordered_by_their_time() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;

    let copies = pools.object_pool_infos(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    assert_eq!(copies.iter().map(|copy| copy.index).collect::<Vec<usize>>(), [1, 0], "the newest copy of the name reads first");
    assert_eq!(copies[0].obj_info.size, SECOND.len() as i64, "the copy that reads first is the one the reads answer with");
    assert_eq!(copies[1].obj_info.size, FIRST.len() as i64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_does_not_hold_the_name_gives_no_copy() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let copies = pools.object_pool_infos(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.unwrap();
    assert_eq!(copies.len(), 1, "the pool that never saw the name is not a copy");
    assert_eq!(copies[0].index, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_no_pool_holds_is_answered_as_absent() {
    let (pools, _) = writable_pools(2, 4);

    let err = pool_infos_failure(&pools, WRITABLE_BUCKET, "never/written", Default::default()).await;
    assert!(is_err_object_not_found(&err), "no pool holds the name: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_no_pool_holds_is_answered_as_that_version_being_absent() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = pool_infos_failure(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { version_id: "no-such-version".to_string(), ..Default::default() }).await;
    assert!(is_err_version_not_found(&err), "the name is held, the version is not: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_cannot_answer_the_read_ends_the_lookup_with_its_error() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.go_offline();
        }
    });
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = pool_infos_failure(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await;
    assert!(!is_err_object_not_found(&err), "a pool that cannot read may hold a newer copy: it is not absence: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_marker_a_pool_holds_is_a_copy_although_its_read_refuses_the_name() {
    let (pools, _) = writable_pools(1, 4);
    write_in_pool(&pools, 0, FIRST, ObjectOptions { versioned: true, ..Default::default() }).await;
    pools.server_pools[0].delete_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();

    let copies = pools.object_pool_infos(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    assert_eq!(copies.len(), 1, "the marker of the pool is a copy of the name");
    assert!(copies[0].obj_info.delete_marker, "and it says that it is a marker");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_condition_of_a_write_is_judged_on_the_newest_copy_across_the_pools() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let options = ObjectOptions { check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    let err = pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "a condition that accepts the version refuses the write: {err:#}");
    assert_eq!(sizes(&seen), vec![SECOND.len() as i64], "the condition judged the copy the reads answer with, not the stale one");

    let seen = Arc::new(Mutex::new(Vec::new()));
    let options = ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() };
    pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.expect("a condition that refuses the version lets the write through");
    assert_eq!(sizes(&seen), vec![SECOND.len() as i64]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_marker_that_is_current_reads_as_an_absent_key_to_the_condition() {
    let (pools, _) = writable_pools(1, 4);
    write_in_pool(&pools, 0, FIRST, ObjectOptions { versioned: true, ..Default::default() }).await;
    pools.server_pools[0].delete_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));

    let options = ObjectOptions { versioned: true, check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.expect("a caller that did not ask for If-Match may write over a current marker");
    assert!(sizes(&seen).is_empty(), "the marker is absence, so there is no current version to judge");

    let options = ObjectOptions { versioned: true, has_if_match: true, check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    let err = pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.unwrap_err();
    assert!(is_err_object_not_found(&err), "If-Match against a current marker fails as an absent key: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_absent_name_refuses_the_condition_of_a_caller_that_asked_for_if_match() {
    let (pools, _) = writable_pools(1, 4);
    let seen = Arc::new(Mutex::new(Vec::new()));

    let options = ObjectOptions { check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, "never/written", &options).await.expect("a write of a new key is not refused by a condition it cannot be judged against");

    let options = ObjectOptions { has_if_match: true, check_precond_fn: Some(condition(true, seen.clone())), ..Default::default() };
    let err = pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, "never/written", &options).await.unwrap_err();
    assert!(is_err_object_not_found(&err), "If-Match requires the key the pools do not hold: {err:#}");
    assert!(sizes(&seen).is_empty(), "neither answer judged a version");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_cannot_be_read_stops_the_condition_before_it_is_judged() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.go_offline();
        }
    });
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let options = ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() };
    let err = pools.check_current_preconditions(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &options).await.unwrap_err();
    assert!(!is_err_object_not_found(&err), "the dark pool is not absence: {err:#}");
    assert!(sizes(&seen).is_empty(), "the condition is not judged while a pool cannot answer");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copies_of_a_version_are_none_when_no_pool_holds_it() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    assert_eq!(copies_of(&pools, NULL_VERSION_ID).await.len(), 1, "the version of an unversioned write is the null one");
    assert!(pools.copies_of_version(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), "no-such-version").await.unwrap().is_none(), "a version no pool holds is absence, not an error");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_that_carries_no_time_refuses_to_move_the_version() {
    let (pools, _) = writable_pools(1, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = movement_failure(&pools, ObjectOptions { no_lock: true, src_pool_idx: 0, ..Default::default() }).await;
    assert!(s3lite_errkit::has(&err, &RequestError::InvalidArgument), "the set layer would stamp the moved copy as the newest one: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_resolver_of_a_move_answers_from_the_copies_the_walk_saw() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let resolver = movement_resolver(&pools, ObjectOptions { m_time: at(1_700_000_000), no_lock: true, src_pool_idx: 0, ..Default::default() }).await;
    let info = answered(&resolver, WRITABLE_OBJECT, ObjectOptions { version_id: NULL_VERSION_ID.to_string(), ..Default::default() }).await.expect("the snapshot holds the version");
    assert_eq!(info.size, FIRST.len() as i64, "the set layer is served the copy the move checked, not a fresh read");

    match answered(&resolver, "another/object", Default::default()).await {
        Ok(info) => panic!("the snapshot answered a name it is not about: {}", info.name),
        Err(err) => assert!(is_err_object_not_found(&err) || is_err_version_not_found(&err), "a name the snapshot is not about is read from the pools, which do not hold it: {err:#}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_snapshot_is_not_the_answer_for_another_bucket_or_another_version_of_the_name() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    let resolver = movement_resolver(&pools, ObjectOptions { m_time: at(1_700_000_000), no_lock: true, src_pool_idx: 0, ..Default::default() }).await;

    let elsewhere = resolver(Ctx::background(), "another-bucket".to_string(), WRITABLE_OBJECT.to_string(), ObjectOptions { version_id: NULL_VERSION_ID.to_string(), ..Default::default() }).await;
    let other_version = answered(&resolver, WRITABLE_OBJECT, ObjectOptions { version_id: V_ABSENT.to_string(), ..Default::default() }).await;

    assert!(elsewhere.is_err(), "the snapshot is about the bucket of the move");
    let err = other_version.err().expect("the snapshot is about the version of the move");
    assert!(is_err_version_not_found(&err), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_takes_the_read_lock_when_the_caller_holds_none() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let resolver = movement_resolver(&pools, ObjectOptions { m_time: at(1_700_000_000), src_pool_idx: 0, ..Default::default() }).await;
    let info = answered(&resolver, WRITABLE_OBJECT, Default::default()).await.expect("the snapshot holds the version");
    assert_eq!(info.size, FIRST.len() as i64, "a caller that named no version is answered the null version of the snapshot");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_is_refused_while_another_pool_holds_a_newer_copy() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;
    write_at(&pools, 1, SECOND, 1_700_000_100).await;

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_000), no_lock: true, src_pool_idx: 0, ..Default::default() }).await;
    assert!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&err).is_some(), "reads answer the newer copy, so the move must stop: {err:#}");
    assert_eq!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&err).unwrap().bucket, WRITABLE_BUCKET, "the refusal names the object the move skipped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_is_refused_when_the_source_copy_is_no_longer_the_one_the_walk_saw() {
    let (pools, _) = writable_pools(2, 4);
    write_at(&pools, 0, FIRST, 1_700_000_000).await;

    let err = movement_failure(&pools, ObjectOptions { m_time: at(1_700_000_500), no_lock: true, src_pool_idx: 0, ..Default::default() }).await;
    assert!(s3lite_errkit::find::<_, VersionNotFound>(&err).is_some(), "the snapshot the walker opened was purged or replaced: {err:#}");
}
