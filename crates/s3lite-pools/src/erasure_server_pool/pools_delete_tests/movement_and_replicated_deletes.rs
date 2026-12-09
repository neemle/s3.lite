use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_movement_delete_of_a_version_both_pools_hold_removes_the_copy_of_the_pool_that_is_not_its_source() {
    let mut deleted_from_the_other = 0;
    for source in 0..2usize {
        let (pools, _) = writable_pools(2, 4);
        let when = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
        let held = ObjectOptions { versioned: true, version_id: V_MOVED.to_string(), m_time: when, ..Default::default() };
        write_into_pool(&pools, 0, WRITABLE_OBJECT, held.clone()).await;
        write_into_pool(&pools, 1, WRITABLE_OBJECT, held.clone()).await;

        let answer = delete(&pools, WRITABLE_OBJECT, ObjectOptions { data_movement: true, src_pool_idx: source as _, ..held }).await;

        let other = 1 - source;
        match answer {
            Ok(info) => {
                deleted_from_the_other += 1;
                assert_eq!(info.name, WRITABLE_OBJECT, "the answer names the object as the caller named it");
                assert!(!pool_holds_moved_version(&pools, other).await, "the copy of the pool the movement does not drain is gone");
                assert!(pool_holds_moved_version(&pools, source).await, "the source pool is never touched by the delete of its own movement");
            }
            Err(err) => {
                assert!(s3lite_errkit::find::<_, DataMovementOverwriteErr>(&err).is_some(), "{err:#}");
                assert!(pool_holds_moved_version(&pools, 0).await && pool_holds_moved_version(&pools, 1).await, "a refused movement deletes nothing");
            }
        }
    }
    assert_eq!(deleted_from_the_other, 1, "the pool the destination falls to is the source of exactly one of the two runs");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_name_no_pool_holds_answers_that_the_object_is_not_there() {
    let (pools, _) = writable_pools(2, 4);

    let err = refused(delete(&pools, "nobody-wrote-this.txt", Default::default()).await);

    assert!(is_err_object_not_found(&err), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_a_version_a_pool_cannot_prove_absent_is_refused_as_a_write_quorum_loss() {
    let (pools, _) = configured_writable_pools(1, 4, |_, disk, drive| {
        if disk >= 2 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });

    let err = refused(delete(&pools, WRITABLE_OBJECT, at_version(V_ABSENT)).await);

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "half of the drives cannot say whether they hold the version: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_purge_of_a_version_the_name_does_not_have_answers_the_missing_version_without_asking_the_condition() {
    let (pools, _) = writable_pools(1, 4);
    write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..at_version(V_ABSENT) }).await);

    assert!(is_err_version_not_found(&err), "{err:#}");
    assert!(seen.lock().unwrap().is_empty(), "there was no version to judge the condition on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_over_a_version_the_pools_cannot_read_is_refused_with_what_they_answered() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, disk, drive| {
        if pool == 0 && disk >= 1 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: V_ABSENT.to_string(), delete_marker: true, refuse_locked_overwrite: true, ..Default::default() }).await);

    assert!(!is_err_version_not_found(&err) && !is_err_object_not_found(&err), "the lock check does not guess a version it could not read: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_change_that_cannot_read_its_version_over_the_drives_is_refused_as_a_write_quorum_loss() {
    let (pools, drives) = writable_pools(1, 4);
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    for drive in drives.iter().take(3) {
        drive.go_offline();
    }

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { metadata_chg: true, versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await);

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_movement_delete_of_a_version_whose_pool_is_emptied_and_no_other_pool_has_room_for_is_refused_as_a_full_node() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 1 {
            drive.total_space = 0;
            drive.free_space = 0;
        }
    });
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    super::super::multipart_new_tests::decommission(&pools, 0);

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { data_movement: true, src_pool_idx: 0, versioned: true, version_id: written.version_id.clone(), m_time: written.mod_time, ..Default::default() }).await);

    assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_a_version_whose_name_the_drives_cannot_read_is_refused_with_what_they_answered() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.raw_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));

    let err = refused(delete(&pools, WRITABLE_OBJECT, at_version(V_ABSENT)).await);

    assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "{err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_of_a_name_the_drives_cannot_read_answers_what_they_answered() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.raw_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { version_id: V_ABSENT.to_string(), check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() }).await);

    assert!(!is_err_object_not_found(&err) && !is_err_version_not_found(&err), "{err:#}");
    assert!(seen.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_of_a_name_whose_current_version_cannot_be_read_is_refused_without_judging_the_condition() {
    let (pools, drives) = writable_pools(1, 4);
    write(&pools, WRITABLE_OBJECT).await;
    for drive in drives.iter().take(3) {
        drive.go_offline();
    }
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() }).await);

    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_some(), "{err:#}");
    assert!(seen.lock().unwrap().is_empty(), "an unverified state is not judged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_purge_of_a_version_that_half_of_the_drives_cannot_say_they_lack_is_refused_as_a_write_quorum_loss() {
    let (pools, _) = configured_writable_pools(1, 4, |_, disk, drive| {
        if disk >= 2 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });
    write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..at_version(V_ABSENT) }).await);

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "{err:#}");
    assert!(seen.lock().unwrap().is_empty(), "there was no version to judge the condition on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_purge_of_a_version_that_half_of_the_drives_cannot_be_asked_for_is_refused_as_a_write_quorum_loss() {
    let (pools, _) = configured_writable_pools(1, 4, |_, disk, drive| {
        if disk >= 2 {
            drive.named_version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });
    write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..at_version(V_ABSENT) }).await);

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "{err:#}");
    assert!(seen.lock().unwrap().is_empty(), "there was no version to judge the condition on");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_of_a_name_nobody_wrote_answers_that_the_name_is_not_there() {
    let (pools, _) = writable_pools(1, 4);
    let seen = Arc::new(Mutex::new(Vec::new()));

    let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), ..Default::default() }).await);

    assert!(is_err_object_not_found(&err) && !is_err_version_not_found(&err), "a delete that names no version is answered NoSuchKey: {err:#}");
    assert!(seen.lock().unwrap().is_empty(), "nothing is judged for a name the node never held");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conditional_delete_whose_addressed_version_the_drives_refuse_to_read_ends_with_that_refusal_whether_it_purges_or_marks() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| drive.named_version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;
    let seen = Arc::new(Mutex::new(Vec::new()));

    for delete_marker in [false, true] {
        let err = refused(delete(&pools, WRITABLE_OBJECT, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), delete_marker, ..at_version(&written.version_id) }).await);

        assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "delete marker {delete_marker}: {err:#}");
    }
    assert!(seen.lock().unwrap().is_empty(), "a version that cannot be read is not judged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_over_a_version_of_a_node_with_one_pool_is_not_looked_up_for_a_lock_first() {
    let (pools, drives) = writable_pools(1, 4);
    let written = write_into_pool(&pools, 0, WRITABLE_OBJECT, versioned()).await;

    let deleted = delete(&pools, WRITABLE_OBJECT, ObjectOptions { versioned: true, version_id: written.version_id.clone(), delete_marker: true, m_time: written.mod_time, refuse_locked_overwrite: true, ..Default::default() }).await.expect("a version no lock protects is not kept from the delete");

    assert_eq!(deleted.version_id, written.version_id, "{deleted:?}");
    assert!(!anywhere_holds(&drives, WRITABLE_OBJECT));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_a_bucket_whose_versioning_is_suspended_leaves_a_marker_over_the_name_the_pool_holds() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, WRITABLE_OBJECT, Default::default()).await;

    let marker = delete(&pools, WRITABLE_OBJECT, ObjectOptions { version_suspended: true, ..Default::default() }).await.expect("a suspended delete adds a marker");

    assert!(marker.delete_marker, "{marker:?}");
    assert!(anywhere_holds(&drives, WRITABLE_OBJECT), "the pool keeps the marker as the record of the delete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replicated_delete_that_names_no_version_of_an_unversioned_name_is_taken_from_every_pool_that_holds_it() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, WRITABLE_OBJECT, Default::default()).await;
    write_into_pool(&pools, 1, WRITABLE_OBJECT, Default::default()).await;

    let replicated = delete(&pools, WRITABLE_OBJECT, ObjectOptions { refuse_locked_overwrite: true, replication_request: true, ..Default::default() }).await.expect("a replicated delete of a name that keeps no versions retires its copies");

    assert_eq!(replicated.name, WRITABLE_OBJECT);
    assert!(!anywhere_holds(&drives, WRITABLE_OBJECT), "no pool keeps a copy");
}
