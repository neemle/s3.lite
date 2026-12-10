use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_rename_quorum_restores_the_original_tier_metadata() {
    let fixture = RestoreSet::new(
        &stored_version(),
        [
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Refuse, Check::CheckFiles, ""),
            (Rename::Refuse, Check::CheckFiles, ""),
        ],
    );
    fixture.install_tier(Some(PAYLOAD));

    let error = fixture
        .restore(restore_options(), publishing_hooks())
        .await
        .unwrap_err();

    assert!(error.downcast_ref::<InsufficientWriteQuorum>().is_some(), "{error:#}");
    for drive in &fixture.drives {
        assert_eq!(drive.renamed().len(), 1, "each staged drive was asked to publish");
        let metadata = drive.metadata();
        assert_eq!(metadata.data_dir, OLD_DIR);
        assert_eq!(metadata.transition_version_id, REMOTE_VERSION);
        assert!(!metadata.metadata.contains_key(xhttp::AMZ_RESTORE));
    }
    assert!(fixture.partial.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn convergence_accepts_a_published_quorum_when_a_rename_acknowledgment_was_lost() {
    let fixture = RestoreSet::new(
        &stored_version(),
        [
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::LoseAcknowledgment, Check::CheckFiles, ""),
            (Rename::Refuse, Check::CheckFiles, ""),
        ],
    );
    fixture.install_tier(Some(PAYLOAD));

    fixture.restore(restore_options(), publishing_hooks()).await.unwrap();

    let published_dir = fixture.drives[0].metadata().data_dir;
    assert_ne!(published_dir, OLD_DIR);
    for drive in &fixture.drives[..3] {
        assert_eq!(drive.metadata().data_dir, published_dir);
    }
    assert_eq!(fixture.drives[3].metadata().data_dir, OLD_DIR);
    fixture.assert_queued_for_heal();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_background_retry_uses_a_fresh_lock_to_converge_a_partial_publication() {
    let fixture = RestoreSet::new(
        &stored_version(),
        [
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Refuse, Check::CheckFiles, ""),
            (Rename::Refuse, Check::CheckFiles, ""),
        ],
    );
    fixture.install_tier(Some(PAYLOAD));
    let ctx = Ctx::background();
    let options = restore_options();
    let stage = fixture.stage(&ctx, &options).await.unwrap();
    let hooks = publishing_hooks();

    let (publication, error) = fixture.commit(&ctx, &stage, &options, &hooks.placed).await;
    assert!(error.unwrap().downcast_ref::<InsufficientWriteQuorum>().is_some());
    let publication = publication.expect("the two renamed copies need convergence");
    assert_eq!(fixture.drives[0].metadata().data_dir, stage.data_dir);
    *fixture.set.deps.ilm.restore_publication_delays.write() = vec![Duration::ZERO];
    let (lock, rx) = signal_lock_release(0);

    fixture.set.recover_restore_publication(publication, lock);
    tokio::time::timeout(Duration::from_secs(5), rx).await.unwrap().unwrap();

    assert!(fixture.drives.iter().all(|drive| drive.metadata().data_dir == OLD_DIR));
    assert!(fixture.partial.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_published_drive_that_turns_read_only_leaves_convergence_to_retry() {
    let fixture = RestoreSet::new(
        &stored_version(),
        [
            (Rename::PublishThenReadOnly, Check::CheckFiles, ""),
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Refuse, Check::CheckFiles, ""),
            (Rename::Refuse, Check::CheckFiles, ""),
        ],
    );
    fixture.install_tier(Some(PAYLOAD));
    *fixture.set.deps.ilm.restore_publication_delays.write() = vec![Duration::ZERO];

    let mut hooks = publishing_hooks();
    let (lock, rx) = signal_lock_release(1);
    hooks.lock = lock;

    let error = fixture.restore(restore_options(), hooks).await.unwrap_err();
    assert!(error.downcast_ref::<InsufficientWriteQuorum>().is_some(), "{error:#}");
    tokio::time::timeout(Duration::from_secs(5), rx).await.unwrap().unwrap();

    assert_ne!(
        fixture.drives[0].metadata().data_dir,
        OLD_DIR,
        "the drive refused its convergence write"
    );
    for drive in &fixture.drives[1..] {
        let metadata = drive.metadata();
        assert_eq!(metadata.data_dir, OLD_DIR);
        assert!(!metadata.metadata.contains_key(xhttp::AMZ_RESTORE));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn publication_stops_if_an_offline_drive_returns_with_an_unknown_attempt() {
    let fixture = restore_with_returning_drive();
    let mut hooks = publishing_hooks();
    let returning = fixture.drives[3].clone();
    hooks.placed = Arc::new(move |_| {
        returning.reconnect_with(newer_attempt_on(&returning), 0);
        Box::pin(async { Ok(()) })
    });

    let error = fixture.restore(restore_options(), hooks).await.unwrap_err();

    assert!(error.downcast_ref::<InsufficientWriteQuorum>().is_some(), "{error:#}");
    assert_eq!(
        fixture.drives[3].metadata().metadata[RESTORE_ATTEMPT_KEY],
        "unseen-restore"
    );
    assert!(fixture.drives[3].renamed().is_empty());
    assert_ne!(
        fixture.drives[0].metadata().data_dir,
        OLD_DIR,
        "the unknown revision stops rollback"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_retry_stops_when_its_readback_finds_an_unknown_attempt() {
    let fixture = restore_with_returning_drive();
    let ctx = Ctx::background();
    let options = restore_options();
    let stage = fixture.stage(&ctx, &options).await.unwrap();
    let returning = &fixture.drives[3];
    returning.reconnect_with(newer_attempt_on(returning), 1);
    let hooks = publishing_hooks();

    let (publication, error) = fixture.commit(&ctx, &stage, &options, &hooks.placed).await;
    assert!(error.unwrap().downcast_ref::<InsufficientWriteQuorum>().is_some());
    let publication = publication.expect("one published drive is below quorum");
    *fixture.set.deps.ilm.restore_publication_delays.write() = vec![Duration::ZERO; 2];
    let passes = Arc::new(AtomicUsize::new(0));
    let checked = passes.clone();
    let lock: RestoreLockFn = Arc::new(move |ctx| {
        checked.fetch_add(1, Ordering::SeqCst);
        take_test_lock(ctx)
    });

    fixture.set.converge_with_retries(&publication, &lock).await;

    assert_eq!(
        passes.load(Ordering::SeqCst),
        1,
        "a superseding revision ends retrying immediately"
    );
    assert_eq!(returning.metadata().metadata[RESTORE_ATTEMPT_KEY], "unseen-restore");
    assert_eq!(
        fixture.drives[0].metadata().data_dir,
        OLD_DIR,
        "the first pass restored known metadata"
    );
}
