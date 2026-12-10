use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn staged_multipart_restore_publishes_under_lock_and_removes_the_replaced_copy() {
    let fixture = RestoreSet::new(
        &stored_version(),
        std::array::from_fn(|_| (Rename::Publish, Check::CheckFiles, OLD_DIR)),
    );
    fixture.install_tier(Some(PAYLOAD));
    let mut options = restore_options();
    options.versioned = true;
    options.transition.restore_date = REQUEST_DATE.into();
    let mut hooks = publishing_hooks();
    let staged = fixture.drives.clone();
    hooks.lock = Arc::new(move |ctx| {
        assert_unpublished_parts(&staged);
        take_test_lock(ctx)
    });

    fixture.restore(options, hooks).await.unwrap();

    let published_dir = fixture.drives[0].metadata().data_dir;
    assert_ne!(published_dir, OLD_DIR);
    uuid::Uuid::parse_str(&published_dir).expect("published shards use a fresh data directory");
    let tmp = fixture.set.sys().tmp();
    for (index, drive) in fixture.drives.iter().enumerate() {
        assert_committed_shard(drive, index + 1, &published_dir, tmp);
    }
    assert!(fixture.partial.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drive_that_loses_a_staged_part_is_skipped_and_heal_is_queued() {
    let fixture = RestoreSet::new(
        &stored_version(),
        [
            (Rename::Publish, Check::CheckFiles, OLD_DIR),
            (Rename::Publish, Check::LostPart, OLD_DIR),
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Publish, Check::CheckFiles, OLD_DIR),
        ],
    );
    fixture.install_tier(Some(PAYLOAD));

    fixture.restore(restore_options(), publishing_hooks()).await.unwrap();

    assert!(
        fixture.drives[1].renamed().is_empty(),
        "the absent shard cannot be published"
    );
    assert_eq!(fixture.drives[1].metadata().data_dir, OLD_DIR);
    for index in [0, 2, 3] {
        assert_ne!(fixture.drives[index].metadata().data_dir, OLD_DIR);
        assert_eq!(
            fixture.drives[index].removed().len(),
            1,
            "a shared old directory must survive"
        );
        assert_eq!(fixture.drives[index].removed()[0].0, fixture.set.sys().tmp());
    }
    fixture.assert_queued_for_heal();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn losing_the_tier_or_getting_a_truncated_copy_cleans_temporary_data() {
    let unavailable = RestoreSet::healthy(&stored_version());
    unavailable.install_tier(None);
    let ctx = Ctx::background();
    let error = unavailable
        .stage(&ctx, &restore_options())
        .await
        .err()
        .expect("the tier configuration is required after reading the generation");
    assert!(
        error.to_string().contains("transition storage class not configured"),
        "{error:#}"
    );
    assert!(unavailable.drives.iter().all(|drive| drive.removed().len() == 1));

    let truncated = RestoreSet::healthy(&stored_version());
    truncated.install_tier(Some(&PAYLOAD[..12]));
    let error = truncated
        .stage(&ctx, &restore_options())
        .await
        .err()
        .expect("the second part is shorter than its recorded length");
    assert!(error.downcast_ref::<IncompleteBody>().is_some(), "{error:#}");
    for drive in &truncated.drives {
        assert_eq!(drive.metadata().data_dir, OLD_DIR);
        assert_eq!(drive.removed().len(), 1);
        assert!(drive.staged_paths().is_empty());
        assert!(drive.renamed().is_empty());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn staging_rejects_a_delete_marker_and_a_version_still_on_the_local_drives() {
    let mut record = stored_version();
    record.deleted = true;
    let deleted = RestoreSet::healthy(&record);
    let ctx = Ctx::background();
    let error = deleted
        .stage(&ctx, &restore_options())
        .await
        .err()
        .expect("a delete marker has no restorable bytes");
    assert!(is_err_method_not_allowed(&error), "{error:#}");
    assert!(deleted.drives.iter().all(|drive| drive.removed().is_empty()));

    record.deleted = false;
    record.transition_status.clear();
    let local = RestoreSet::healthy(&record);
    let error = local
        .stage(&ctx, &restore_options())
        .await
        .err()
        .expect("the recorded transition must be complete");
    let state = error
        .downcast_ref::<InvalidObjectState>()
        .expect("invalid transition state");
    assert_eq!((&*state.bucket, &*state.object), (BUCKET, OBJECT));
    assert!(local.drives.iter().all(|drive| drive.removed().is_empty()));
}

#[tokio::test]
async fn a_readable_generation_with_an_invalid_erasure_block_size_is_refused_before_staging() {
    let mut record = stored_version();
    record.erasure.block_size = 0;
    let fixture = RestoreSet::healthy(&record);

    let error = fixture
        .stage(&Ctx::background(), &restore_options())
        .await
        .err()
        .expect("a zero block size cannot encode the shards");

    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
    assert!(fixture.drives.iter().all(|drive| drive.removed().is_empty()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn three_available_drives_can_stage_a_version_from_a_suspended_bucket() {
    let mut fixture = RestoreSet::healthy(&stored_version());
    fixture.install_tier(Some(PAYLOAD));
    let disks = fixture.set.get_disks();
    fixture.set.get_disks = Arc::new(move || vec![disks[0].clone(), None, disks[2].clone(), disks[3].clone()]);
    let mut options = restore_options();
    options.version_suspended = true;

    let stage = fixture.stage(&Ctx::background(), &options).await.unwrap();

    assert_eq!(stage.version_id, VERSION);
    assert_eq!(stage.staged, [true, false, true, true]);
    assert!(fixture.drives[1].staged_paths().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commit_refuses_to_publish_when_fewer_than_a_quorum_of_the_staged_drives_remain_online() {
    let fixture = RestoreSet::new(
        &stored_version(),
        [
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Publish, Check::Disconnected, ""),
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Publish, Check::CheckFiles, ""),
        ],
    );
    fixture.install_tier(Some(PAYLOAD));
    let ctx = Ctx::background();
    let options = restore_options();
    let stage = fixture.stage(&ctx, &options).await.unwrap();
    assert_eq!(stage.staged, [true, false, true, true]);
    fixture.drives[0].disconnect();
    let hooks = publishing_hooks();

    let (publication, error) = fixture.commit(&ctx, &stage, &options, &hooks.placed).await;

    assert!(publication.is_none(), "no publication was attempted");
    let error = error.expect("only two of the three staged shards are available");
    let quorum = error
        .downcast_ref::<InsufficientWriteQuorum>()
        .expect("write quorum reported for the object");
    assert_eq!((&*quorum.bucket, &*quorum.object), (BUCKET, OBJECT));
    assert!(fixture.drives.iter().all(|drive| drive.renamed().is_empty()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commit_keeps_the_replacement_if_the_transition_changed_after_staging() {
    let fixture = RestoreSet::healthy(&stored_version());
    fixture.install_tier(Some(PAYLOAD));
    let ctx = Ctx::background();
    let options = restore_options();
    let stage = fixture.stage(&ctx, &options).await.unwrap();
    for drive in &fixture.drives {
        let mut newer = drive.metadata();
        newer.transition_version_id = "replaced-tier-copy".into();
        drive.replace_metadata(newer);
    }
    let hooks = publishing_hooks();

    let (publication, error) = fixture.commit(&ctx, &stage, &options, &hooks.placed).await;

    assert!(publication.is_none());
    let error = error.expect("the staged copy belongs to an older transition");
    assert!(error.downcast_ref::<InvalidObjectState>().is_some(), "{error:#}");
    for drive in &fixture.drives {
        assert!(drive.renamed().is_empty());
        assert_eq!(drive.metadata().transition_version_id, "replaced-tier-copy");
    }
}
