use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_that_carries_an_ilm_expiry_no_rule_of_the_bucket_supports_keeps_its_error() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, WRITABLE_OBJECT, FIRST, versioned()).await;

    let expiry = ObjectOptions { versioned: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };
    let ctx = Ctx::background();
    let (deleted, errs) = delete(&pools, &ctx, &[(WRITABLE_OBJECT, &written.version_id)], expiry).await;

    let err = errs[0].as_ref().expect("an expiry of a version is checked with the versions of every pool");
    assert!(s3lite_errkit::find::<_, LifecycleError>(err).is_some(), "the bucket carries no ILM rule, so the expiry cannot apply: {err:#}");
    assert!(!deleted[0].found, "a rejected expiry deletes nothing");
    let kept = info_of(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the rejected expiry left the version where it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_whose_names_are_all_refused_keeps_every_error_and_touches_no_drive() {
    let (pools, drives) = writable_pools(2, 4);

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("", ""), ("", "")], Default::default()).await;

    for err in &errs {
        let err = err.as_ref().expect("an empty name is refused");
        assert!(s3lite_errkit::find::<_, ObjectNameInvalid>(err).is_some(), "{err:#}");
    }
    assert!(deleted.iter().all(|object| !object.found));
    assert!(drives.iter().all(|drive| drive.deleted_versions.lock().is_empty()), "no drive was asked to delete anything");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_of_two_pools_answers_the_pool_that_holds_the_name_when_the_first_pool_holds_nothing() {
    let (pools, _) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, Default::default()).await.unwrap();

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], Default::default()).await;

    assert!(errs[0].is_none(), "{errs:?}");
    assert!(deleted[0].found, "the answer of the first pool, which held nothing, is replaced by the answer of the pool that did");
    assert!(is_err_object_not_found(&read_failure(&pools, "second-pool.txt", Default::default()).await));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_pool_that_cannot_answer_for_a_name_makes_the_request_refuse_it_and_keeps_the_copy_of_the_pool_that_holds_it() {
    let (pools, drives) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, Default::default()).await.unwrap();
    for drive in drives.iter().filter(|drive| drive.endpoint.pool_idx == 0 && drive.endpoint.disk_idx < 3) {
        drive.go_offline();
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], Default::default()).await;

    let err = errs[0].as_ref().expect("a pool that cannot say whether it holds a copy may hold the only one: the removal is refused");
    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(err).is_some(), "{err:#}");
    assert!(!deleted[0].found);
    assert_eq!(info_of(&pools, "second-pool.txt", Default::default()).await.size, FIRST.len() as i64, "the copy of the second pool is still there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_pool_that_lost_half_of_its_drives_does_not_hide_the_removal_made_in_the_pool_that_holds_the_name() {
    let (pools, drives) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, Default::default()).await.unwrap();
    for drive in drives.iter().filter(|drive| drive.endpoint.pool_idx == 0 && drive.endpoint.disk_idx < 2) {
        drive.go_offline();
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], Default::default()).await;

    assert!(errs[0].is_none(), "the pool that holds the name removed it: {errs:?}");
    assert!(deleted[0].found);
    assert!(is_err_object_not_found(&read_failure(&pools, "second-pool.txt", Default::default()).await));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_that_carries_an_ilm_expiry_the_rule_supports_removes_the_noncurrent_versions_it_names() {
    let (pools, _) = writable_pools(2, 4);
    noncurrent_versions_expire_after_a_day(&pools);
    let mut written = Vec::new();
    for secs in [1_700_000_000, 1_700_000_100, 1_700_000_200] {
        written.push(write(&pools, WRITABLE_OBJECT, FIRST, ObjectOptions { versioned: true, m_time: s3lite_time::Timestamp::from_secs_nanos(secs, 0), ..Default::default() }).await);
    }

    let expiry = ObjectOptions { versioned: true, expiration: ExpirationOptions { expire: true, ..Default::default() }, ..Default::default() };
    let (deleted, errs) = delete(&pools, &Ctx::background(), &[(WRITABLE_OBJECT, &written[0].version_id), (WRITABLE_OBJECT, &written[1].version_id)], expiry).await;

    assert!(errs.iter().all(Option::is_none), "both versions are noncurrent and due: {errs:?}");
    assert!(deleted.iter().all(|object| object.found), "both removals were reported");
    for gone in &written[..2] {
        let error = read_failure(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: gone.version_id.clone(), ..Default::default() }).await;
        assert!(is_err_version_not_found(&error), "{error:#}");
    }
    assert_eq!(info_of(&pools, WRITABLE_OBJECT, versioned()).await.version_id, written[2].version_id, "the latest version is not what the rule expires");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_the_first_pool_cannot_write_is_replaced_by_the_marker_the_other_pool_wrote() {
    let (pools, drives) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, versioned()).await.unwrap();
    for drive in drives.iter().filter(|drive| drive.endpoint.pool_idx == 0) {
        drive.delete_failures.lock().push_back(StorageError::DiskFull);
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], versioned()).await;

    assert!(errs[0].is_none(), "the pool that wrote the marker answers for the name: {errs:?}");
    assert!(deleted[0].found && deleted[0].delete_marker, "{:?}", deleted[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_no_pool_can_write_keeps_the_error_of_the_first_pool() {
    let (pools, drives) = writable_pools(2, 4);
    write(&pools, "second-pool.txt", FIRST, versioned()).await;
    for drive in &drives {
        drive.delete_failures.lock().push_back(StorageError::DiskFull);
    }

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", "")], versioned()).await;

    let err = errs[0].as_ref().expect("no pool wrote the marker");
    assert!(!is_err_object_not_found(err), "{err:#}");
    assert!(!deleted[0].found, "{:?}", deleted[0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bulk_delete_of_a_version_only_the_second_pool_holds_answers_that_the_version_was_found() {
    let (pools, _) = writable_pools(2, 4);
    let mut body = body_of(FIRST);
    let written = pools.server_pools[1].put_object(ObjectRef::new(WRITABLE_BUCKET, "second-pool.txt"), &mut body, versioned()).await.unwrap();

    let (deleted, errs) = delete(&pools, &Ctx::background(), &[("second-pool.txt", &written.version_id)], versioned()).await;

    assert!(errs[0].is_none(), "{errs:?}");
    assert!(deleted[0].found, "the first pool held no such version; the answer of the pool that did is the one kept");
    assert_eq!(deleted[0].version_id, written.version_id);
    let gone = read_failure(&pools, "second-pool.txt", ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert!(is_err_version_not_found(&gone), "the named version is gone: {gone:#}");
}
