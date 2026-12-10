use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_is_refused_when_a_pool_without_a_copy_cannot_prove_the_version_is_absent() {
    // The other pool holds no copy of the version, and half of its drives cannot read the metadata of
    // the name at all. Reading that pool still answers "not here" with a read quorum, but
    // acknowledging a purge needs more drives than that: the drives that do not answer may hold a
    // copy the purge would leave behind.
    let (pools, drives) = configured_writable_pools(2, 4, |pool, disk, drive| {
        if pool == 1 && disk >= 2 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskNotFound));
        }
    });
    let written = write_into_pool_with(&pools, 0, FIRST, versioned()).await;

    let named = ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() };
    let err = delete(&pools, named).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, InsufficientWriteQuorum>(&err).is_some(), "a pool that cannot prove the absence cannot acknowledge the purge: {err:#}");
    assert_eq!(info_in_pool(&pools, 0, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await.version_id, written.version_id, "the refused purge left the version where it was");
    assert!(holds(&drives, 0), "the pool that holds the copy still holds it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_of_an_unversioned_key_is_refused_when_a_pool_goes_dark_before_its_null_version_is_read() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool(&pools, 0, FIRST).await;
    let seen = judged();
    // The pool that holds no copy stops answering while the condition of the delete is judged. The
    // name was read from the healthy pool a moment before, so this is not absence: the null version
    // the callbacks judge simply cannot be read, and a delete is never acknowledged on a half-read node.
    let dark = drives.clone();
    let judged_in_condition = seen.clone();
    let condition = Arc::new(move |info: ObjectInfo| -> BoxFuture<'static, bool> {
        judge(&judged_in_condition, &info, None, "condition");
        for drive in drives_of(&dark, 1) {
            drive.go_offline();
        }
        Box::pin(async move { false })
    });

    let err = delete(&pools, ObjectOptions {
        check_precond_fn: Some(condition),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap_err();

    assert!(!is_err_object_not_found(&err) && !is_err_version_not_found(&err), "an unreadable pool is not an absent one: {err:#}");
    assert_eq!(answers_of(&seen), vec!["condition::read".to_string()], "the delete stopped before the metadata callback judged anything");
    assert_eq!(info_in_pool(&pools, 0, Default::default()).await.size, FIRST.len() as i64, "the null version of the key is still readable where it is held");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_null_marker_another_pool_holds_is_the_version_the_callbacks_judge_of_a_suspended_bucket() {
    let (pools, _) = writable_pools(2, 4);
    // The key was written while the bucket was versioned, and the bucket was then suspended: the
    // delete of that period left a null delete marker in the pool that held the copy.
    write_into_pool_with(&pools, 1, FIRST, ObjectOptions { versioned: true, m_time: at(1_700_000_000), ..Default::default() }).await;
    pools.server_pools[1].delete_object(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, ObjectOptions { version_suspended: true, m_time: at(1_700_000_100), ..Default::default() }).await.unwrap();
    // A later write of the same name landed in the other pool, and it is the copy that wins reads.
    let newest = write_into_pool_with(&pools, 0, SECOND, ObjectOptions { versioned: true, m_time: at(1_700_000_200), ..Default::default() }).await;
    let seen = judged();

    delete(&pools, ObjectOptions {
        version_suspended: true,
        check_precond_fn: Some(condition(false, seen.clone())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(
        answers_of(&seen),
        vec![format!("condition:{}:read", newest.version_id), format!("metadata:{NULL_VERSION_ID}:absent")],
        "the condition judges the copy that wins reads, and the version with no id it asks for is the marker of the other pool"
    );
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the delete hid the name again");
    let kept = info_in_pool(&pools, 0, ObjectOptions { versioned: true, version_id: newest.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, newest.version_id, "the version the marker hides is kept as history");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_callbacks_of_a_purge_judge_the_addressed_version_itself() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let seen = judged();

    delete(&pools, ObjectOptions {
        versioned: true,
        version_id: written.version_id.clone(),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec![format!("metadata:{}:read", written.version_id)], "the version the caller named is the version the callbacks judge, merged from the pools that answered it");
    let err = read_failure(&pools, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert!(is_err_object_not_found(&err) || is_err_version_not_found(&err), "the purged version is gone: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_whose_pool_answers_that_the_object_is_gone_is_still_retired() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool_with(&pools, 0, FIRST, ObjectOptions { m_time: at(1_700_000_000), ..Default::default() }).await;
    write_into_pool_with(&pools, 1, SECOND, ObjectOptions { m_time: at(1_700_000_100), ..Default::default() }).await;
    for drive in drives_of(&drives, 0) {
        drive.delete_failures.lock().push_back(StorageError::FileNotFound);
    }

    delete(&pools, ObjectOptions { check_precond_fn: Some(condition(false, judged())), ..Default::default() }).await.unwrap();

    assert!(!holds(&drives, 1), "the authoritative copy was removed after the other pool answered");
    assert!(pools.server_pools[1].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.is_err(), "a pool that answers that the name is gone already has agreed: the delete is acknowledged and the authoritative copy went with it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_whose_pool_answers_that_the_version_is_gone_is_still_retired() {
    let (pools, drives) = writable_pools(2, 4);
    write_into_pool_with(&pools, 0, FIRST, ObjectOptions { m_time: at(1_700_000_000), ..Default::default() }).await;
    write_into_pool_with(&pools, 1, SECOND, ObjectOptions { m_time: at(1_700_000_100), ..Default::default() }).await;
    for drive in drives_of(&drives, 0) {
        drive.delete_failures.lock().push_back(StorageError::FileVersionNotFound);
    }

    delete(&pools, ObjectOptions { check_precond_fn: Some(condition(false, judged())), ..Default::default() }).await.unwrap();

    assert!(!holds(&drives, 1), "the authoritative copy was removed after the other pool answered");
    assert!(pools.server_pools[1].get_object_info(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, Default::default()).await.is_err(), "a pool that no longer holds that version has agreed too: the delete is acknowledged and the authoritative copy went with it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_retention_gate_of_an_unversioned_key_alone_decides_the_delete() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await;
    let seen = judged();

    delete(&pools, ObjectOptions {
        refuse_locked_overwrite: true,
        eval_retention_bypass_fn: Some(retention_gate(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec!["gate::read".to_string()], "the gate judged the null version of the key, and no metadata callback was there to judge it again");
    assert!(is_err_object_not_found(&read_failure(&pools, Default::default()).await), "the gate allowed the delete, so the key is gone and its marker replacement needs no second refusal");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_replication_decision_of_the_metadata_callback_travels_with_the_delete() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, Default::default()).await;
    let seen = judged();

    let removed = delete(&pools, ObjectOptions {
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(replicating_metadata_callback(seen.clone(), "arn:aws:s3:::replica")),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(answers_of(&seen), vec!["metadata::read".to_string()], "the callback judged the null version of the key once, and the condition that came before it judged the same name");
    assert_eq!(removed.replication_decision, "arn:aws:s3:::replica=true;false;arn:aws:s3:::replica;replica-rule", "the decision the callback made for the delete is the decision the delete reports to the caller");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_marker_a_replicated_delete_names_with_its_header_is_judged_as_an_absent_version() {
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let marker = delete(&pools, versioned()).await.unwrap();
    let seen = judged();

    let removed = delete(&pools, ObjectOptions {
        check_precond_fn: Some(condition(false, judged())),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..replicated_marker_delete(marker.version_id.clone())
    })
    .await
    .unwrap();

    assert_eq!(
        answers_of(&seen),
        vec![format!("metadata:{}:absent", marker.version_id)],
        "the caller said the version it names is a marker, so the callback is handed the failure of reading a marker as data, not the refusal a metadata update of it would get"
    );
    assert_eq!((removed.version_id, removed.delete_marker), (marker.version_id.clone(), true), "the marker the header names is the version the delete answers");
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the name stays hidden: the target applies the marker the source replicated, it does not uncover the version under it");
    let kept = info_of(&pools, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the version the marker hides is still history");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_replicated_marker_of_a_suspended_key_is_judged_on_the_versions_of_the_name() {
    // The same header on a request with no versionId: the marker this site has to
    // write is not a version it holds, so the callbacks judge the versions of the
    // name instead of the null version an unversioned key would stand for.
    let (pools, _) = writable_pools(2, 4);
    let written = write(&pools, FIRST, versioned()).await;
    let seen = judged();

    let answered = delete(&pools, ObjectOptions {
        versioned: false,
        version_suspended: true,
        version_id: String::new(),
        delete_marker: true,
        replication_request: true,
        refuse_locked_overwrite: true,
        check_precond_fn: Some(condition(false, judged())),
        eval_retention_bypass_fn: Some(retention_gate(seen.clone(), false)),
        eval_metadata_fn: Some(metadata_callback(seen.clone(), false)),
        ..Default::default()
    })
    .await
    .unwrap();

    assert_eq!(
        answers_of(&seen),
        vec![format!("gate:{}:read", written.version_id), format!("metadata:{}:read", written.version_id)],
        "a marker delete is not the unqualified delete of a null version: the gate judged the versions of the name and left the locked-overwrite refusal standing, and the callback judged the same versions"
    );
    assert!(answered.delete_marker, "the suspended bucket answers with the marker the request describes");
    assert!(is_err_object_not_found(&read_failure(&pools, versioned()).await), "the name now reads as absent");
    let kept = info_of(&pools, ObjectOptions { versioned: true, version_id: written.version_id.clone(), ..Default::default() }).await;
    assert_eq!(kept.version_id, written.version_id, "the version written while the bucket was versioned is still history");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_replacement_gate_refuses_the_delete_of_an_unversioned_key_whose_version_is_under_legal_hold() {
    let (pools, drives) = writable_pools(2, 4);
    let held = HashMap::from([(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string())]);
    write_into_pool(&pools, 1, FIRST).await;
    write_into_pool_with(&pools, 0, SECOND, ObjectOptions { user_defined: held, ..Default::default() }).await;
    let seen = judged();

    let err = delete(&pools, ObjectOptions { refuse_locked_overwrite: true, eval_metadata_fn: Some(metadata_callback(seen.clone(), false)), ..Default::default() }).await.err().expect("the version is under a legal hold");

    assert!(s3lite_errkit::find::<_, ObjectLocked>(&err).is_some(), "{err:#}");
    assert!(holds(&drives, 0) || holds(&drives, 1), "nothing was deleted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_replacement_gate_of_a_versioned_key_has_no_null_version_to_refuse() {
    let (pools, _) = writable_pools(2, 4);
    write(&pools, FIRST, versioned()).await;
    let seen = judged();

    let marker = delete(&pools, ObjectOptions { refuse_locked_overwrite: true, check_precond_fn: Some(condition(false, seen.clone())), eval_metadata_fn: Some(metadata_callback(seen.clone(), false)), ..versioned() }).await.expect("a versioned delete is not a replacement of the null version");

    assert!(marker.delete_marker, "{marker:?}");
    assert_eq!(answers_of(&seen).len(), 2, "the condition and the callback judged the logical version once each");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_versions_of_a_name_the_drives_cannot_be_asked_for_end_the_delete_of_its_latest_version_with_that_failure() {
    let (pools, drives) = configured_writable_pools(2, 4, |_, _, drive| drive.named_version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::DiskFull)));
    write(&pools, FIRST, versioned()).await;
    let seen = judged();

    let err = delete(&pools, ObjectOptions { check_precond_fn: Some(condition(false, seen.clone())), eval_metadata_fn: Some(metadata_callback(seen.clone(), false)), ..versioned() }).await.err().expect("the drives refuse the read of the version");

    assert!(s3lite_errkit::find::<_, StorageFull>(&err).is_some(), "{err:#}");
    assert!(holds(&drives, 0) || holds(&drives, 1), "nothing was deleted");
}
