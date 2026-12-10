use super::*;

#[tokio::test]
async fn publication_lock_refusal_preserves_a_superseding_attempt() {
    let mut set = offline_restore_set();
    set.get_disks = Arc::new(|| panic!("a refused lock must prevent a generation read"));
    let clears = Arc::new(AtomicUsize::new(0));
    let observed = clears.clone();
    let mut hooks = RestoreHooks {
        lock: Arc::new(|_| Box::pin(async { Err(RestoreLockRefused.into()) })),
        placed: Arc::new(|_| panic!("a refused lock must prevent the placement check")),
        clear: Arc::new(move || { observed.fetch_add(1, Ordering::SeqCst); }),
    };
    let state = RestoreStage { version_id: VERSION.to_string(), ..Default::default() };
    let options = ObjectOptions::default();
    let placed = hooks.placed.clone();
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "o" }, state: &state, options: &options, placed: &placed };

    let failure = set.publish_staged(&Ctx::background(), &commit, &hooks).await.unwrap_err();
    assert!(failure.downcast_ref::<RestoreLockRefused>().is_some());
    assert_eq!(clears.load(Ordering::SeqCst), 1);

    hooks.lock = Arc::new(|_| Box::pin(async { Err(RestoreError::RestoreSuperseded.into()) }));
    let failure = set.publish_staged(&Ctx::background(), &commit, &hooks).await.unwrap_err();
    assert!(s3lite_errkit::has(&failure, &RestoreError::RestoreSuperseded));
    assert_eq!(clears.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_failed_generation_read_after_placement_cannot_create_a_publication() {
    let mut set = offline_restore_set();
    let steps = Arc::new(Mutex::new(Vec::new()));
    let looked_up = steps.clone();
    set.get_disks = Arc::new(move || {
        looked_up.lock().unwrap().push("read");
        vec![None; 4]
    });
    let placed_steps = steps.clone();
    let placed: RestorePlacedFn = Arc::new(move |_| {
        placed_steps.lock().unwrap().push("placed");
        Box::pin(async { Ok(()) })
    });
    let state = RestoreStage { fi: staged_version(), version_id: VERSION.to_string(), ..Default::default() };
    let options = ObjectOptions::default();
    let commit = RestoreCommit {
        obj: ObjRef { bucket: "bucket", object: "dir/object" },
        state: &state,
        options: &options,
        placed: &placed,
    };

    let (publication, error) = set.commit_restore(&Ctx::background(), &commit).await;
    assert!(publication.is_none());
    let error = error.expect("all drives are offline");
    let quorum = s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).expect("read quorum failure");
    assert_eq!(quorum.bucket, "bucket");
    assert_eq!(quorum.object, "dir/object");
    assert_eq!(*steps.lock().unwrap(), ["placed", "read"]);
}

#[tokio::test]
async fn convergence_with_all_drives_offline_leaves_the_publication_incomplete() {
    let set = offline_restore_set();
    let publication = offline_publication();
    let (held, published, converged) = publication.classify(&Ctx::background(), &set.get_disks()).await.unwrap();
    assert_eq!(held, [false; 4]);
    assert_eq!((published, converged), (0, 0));
    let (outcome, error) = set.converge_restore(&s3lite_ctx::Ctx::background(), &publication).await;
    assert_eq!(outcome, RestoreConvergence::RestoreIncomplete);
    let error = error.expect("too few drives for write quorum");
    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum), "{error:#}");
}

#[tokio::test(start_paused = true)]
async fn cleanup_retries_take_a_fresh_lock_and_stop_after_shutdown() {
    let set = offline_restore_set();
    let pause = Duration::from_secs(1);
    *set.deps.ilm.restore_publication_delays.write() = vec![pause; 3];
    let shutdown = set.deps.ilm.restore_shutdown.clone();
    let contexts = Arc::new(Mutex::new(Vec::<Ctx>::new()));
    let releases = Arc::new(AtomicUsize::new(0));
    let received = contexts.clone();
    let released = releases.clone();
    let stop = shutdown.clone();

    let lock: RestoreLockFn = Arc::new(move |ctx| {
        let first_try = {
            let mut previous = received.lock().unwrap();
            assert!(previous.iter().all(Ctx::is_cancelled));
            assert!(!ctx.is_cancelled());
            previous.push(ctx.clone());
            previous.len() == 1
        };
        if first_try {
            return Box::pin(async { Err(RestoreLockRefused.into()) });
        }
        let unlock_context = ctx.clone();
        let released = released.clone();
        let stop = stop.clone();
        let unlock: Box<dyn FnOnce() + Send> = Box::new(move || {
            assert!(!unlock_context.is_cancelled());
            released.fetch_add(1, Ordering::SeqCst);
            stop.cancel();
        });
        Box::pin(async move { Ok((LockContext { ctx, cancel: None }, unlock)) })
    });

    set.converge_with_retries(&offline_publication(), &lock).await;
    assert!(shutdown.is_cancelled());
    assert_eq!(releases.load(Ordering::SeqCst), 1);
    let contexts = contexts.lock().unwrap();
    assert_eq!(contexts.len(), 2);
    assert!(contexts.iter().all(Ctx::is_cancelled));
}

#[tokio::test]
async fn strict_unit_restore_lock_hook_releases_the_acquired_context_once() {
    let acquired = Arc::new(AtomicUsize::new(0));
    let released = Arc::new(AtomicUsize::new(0));
    let hook = RestoreLockSpy { fails: false, acquired: acquired.clone(), released: released.clone() }.hook();

    let (lock, release) = hook(s3lite_ctx::Ctx::background()).await.unwrap();
    assert!(lock.cancel.is_none());
    assert_eq!(acquired.load(Ordering::SeqCst), 1);
    release();
    assert_eq!(released.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn strict_unit_restore_lock_hook_propagates_typed_refusal_without_release() {
    let acquired = Arc::new(AtomicUsize::new(0));
    let released = Arc::new(AtomicUsize::new(0));
    let hook = RestoreLockSpy { fails: true, acquired: acquired.clone(), released: released.clone() }.hook();

    let result = hook(s3lite_ctx::Ctx::background()).await;
    let Err(error) = result else { panic!("the lock refusal must be returned") };
    assert!(error.downcast_ref::<RestoreLockRefused>().is_some());
    assert_eq!(acquired.load(Ordering::SeqCst), 1);
    assert_eq!(released.load(Ordering::SeqCst), 0);
}

#[test]
fn publication_keeps_prior_revision_evidence_when_the_convergence_entry_cannot_be_serialized() {
    let set = offline_restore_set();
    let entry = FileInfo {
        data_dir: "unrecognized-data-directory".to_string(),
        ..staged_version()
    };
    let before = revision_of("original drive revision");
    let state = RestoreStage {
        version_id: VERSION.to_string(),
        staged: vec![false; 4],
        ..Default::default()
    };
    let generation = RestoreGeneration {
        fi: entry,
        disks: vec![None; 4],
        revs: vec![None, Some(before.clone()), None, None],
        ..Default::default()
    };
    let options = ObjectOptions::default();
    let placed: RestorePlacedFn = Arc::new(|_| Box::pin(async { Ok(()) }));
    let commit = RestoreCommit {
        obj: ObjRef {
            bucket: "archive",
            object: "reports/summary",
        },
        state: &state,
        options: &options,
        placed: &placed,
    };
    let plan = set.plan_publication(&commit, &generation);

    assert!(plan.publication.before[1].as_ref() == Some(&before));
    assert!(plan.publication.any_before.contains(&before));
    assert!(matches!(
        plan.publication.known_entry(&before, 1),
        Ok(KnownEntry::Before)
    ));
    assert!(plan.publication.conv_keys.is_empty());
    assert!(
        plan.publication
            .conv
            .iter()
            .all(|entry| entry.data_dir == "unrecognized-data-directory")
    );
    assert!(plan.publication.published.is_empty());
    assert!(plan.targets.iter().all(Option::is_none));
}
