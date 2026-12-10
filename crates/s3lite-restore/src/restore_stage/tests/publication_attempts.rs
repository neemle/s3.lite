use super::*;

#[test]
fn commit_accepts_metadata_changes_but_rejects_replaced_content_with_the_object_identity() {
    let state = RestoreStage { fi: staged_version(), version_id: VERSION.to_string(), ..Default::default() };
    let placed: RestorePlacedFn = Arc::new(|_| Box::pin(async { Ok(()) }));
    let options = ObjectOptions::default();
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "dir/o" }, state: &state, options: &options, placed: &placed };
    let set = offline_restore_set();

    let mut generation = RestoreGeneration { fi: state.fi.clone(), ..Default::default() };
    generation.fi.metadata.insert("x-amz-meta-note".to_string(), "updated after staging".to_string());
    set.check_commit_allowed(&generation, &commit).unwrap();

    generation.fi.transition_version_id = "replacement".to_string();
    let error = set.check_commit_allowed(&generation, &commit).unwrap_err();
    let state_error = s3lite_errkit::find::<_, InvalidObjectState>(&error).expect("replaced content is no longer restorable");
    assert_eq!(state_error.bucket, "b");
    assert_eq!(state_error.object, "dir/o");
}

#[test]
fn publication_remembers_the_attempt_version_and_layout_and_starts_with_no_recorded_drives() {
    let mut state = RestoreStage { version_id: VERSION.to_string(), data_dir: "staged-data".to_string(), ..Default::default() };
    let placed: RestorePlacedFn = Arc::new(|_| Box::pin(async { Ok(()) }));
    let mut options = ObjectOptions::default();
    options.transition.attempt = Some(Arc::new(RestoreAttempt { id: "attempt-id".to_string(), version_id: VERSION.to_string(), ..Default::default() }));
    let generation = RestoreGeneration { fi: staged_version(), ..Default::default() };
    let set = offline_restore_set();
    let obj = ObjRef { bucket: "b", object: "dir/o" };
    let commit = RestoreCommit { obj, state: &state, options: &options, placed: &placed };
    let publication = set.new_publication(&commit, &generation, 4);

    assert_eq!(publication.bucket, "b");
    assert_eq!(publication.object, "dir/o");
    assert_eq!(publication.version_id, VERSION);
    assert_eq!(publication.uv, [0x6c, 0x1a, 0x2f, 0x64, 0x8f, 0x6e, 0x4b, 0xd2, 0x9b, 0x1e, 0x0c, 0x7a, 0x8d, 0x9e, 0x1f, 0x23]);
    assert_eq!(publication.data_dir, "staged-data");
    let attempt = publication.attempt.as_ref().unwrap();
    assert_eq!(attempt.id, "attempt-id");
    assert_eq!(attempt.version_id, VERSION);
    assert_eq!(publication.quorum, 3, "an even data/parity split requires the extra write");
    assert_eq!(publication.dist, [1, 2, 3, 4]);
    assert_eq!(publication.before.len(), 4);
    assert!(publication.before.iter().all(Option::is_none));
    assert_eq!(publication.conv.len(), 4);
    assert!(publication.any_before.is_empty() && publication.published.is_empty() && publication.conv_keys.is_empty());

    state.version_id = "null".to_string();
    options.transition.attempt = None;
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "dir/o" }, state: &state, options: &options, placed: &placed };
    let publication = set.new_publication(&commit, &generation, 4);
    assert_eq!(publication.version_id, "null");
    assert_eq!(publication.uv, [0; 16]);
    assert!(publication.attempt.is_none());
}

#[tokio::test]
async fn publication_records_offline_drive_revisions_in_shard_order_and_cannot_rename_to_them() {
    let mut entry = drive_entry();
    entry.volume = "b".to_string();
    entry.name = "o".to_string();
    entry.data_dir = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f24".to_string();
    entry.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0);
    entry.erasure.distribution = vec![4, 2, 1, 3];
    let state = RestoreStage { fi: entry.clone(), version_id: VERSION.to_string(), staged: vec![true; 4], ..Default::default() };
    let generation = RestoreGeneration {
        fi: entry,
        disks: vec![None; 4],
        revs: vec![Some(revision_of("first drive")), None, Some(revision_of("third drive")), None],
        ..Default::default()
    };
    let placed: RestorePlacedFn = Arc::new(|_| Box::pin(async { Ok(()) }));
    let options = ObjectOptions::default();
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "o" }, state: &state, options: &options, placed: &placed };
    let set = offline_restore_set();
    let plan = set.plan_publication(&commit, &generation);

    assert_eq!(plan.publication.dist, [4, 2, 1, 3]);
    assert!(plan.publication.before[0].as_ref() == Some(&revision_of("third drive")));
    assert!(plan.publication.before[1].is_none());
    assert!(plan.publication.before[2].is_none());
    assert!(plan.publication.before[3].as_ref() == Some(&revision_of("first drive")));
    assert_eq!(plan.publication.any_before.len(), 2);
    assert!(plan.publication.published.is_empty());
    assert_eq!(plan.targets.len(), 4);
    assert!(plan.targets.iter().all(Option::is_none));
    for (slot, convergence) in plan.publication.conv.iter().enumerate() {
        assert_eq!(convergence.erasure.index as usize, slot + 1);
        assert!(!convergence.metadata.contains_key(RESTORE_ATTEMPT_KEY));
        assert!(plan.publication.conv_keys.contains(&file_info_revision(convergence).unwrap()));
    }

    let (errors, replaced) = set.rename_staged(&s3lite_ctx::Ctx::background(), &commit, &plan).await;
    assert_eq!(errors.len(), 4);
    assert!(errors.iter().all(|error| s3lite_errkit::has(error.as_ref().unwrap(), &StorageError::DiskNotFound)));
    assert_eq!(replaced, [""; 4]);
}

#[test]
fn abandoning_a_failed_attempt_clears_its_marker_unless_the_version_was_superseded() {
    let clears = Arc::new(AtomicUsize::new(0));
    let called = clears.clone();
    let hooks = RestoreHooks {
        lock: Arc::new(|_| panic!("abandoning delegates marker cleanup to its hook")),
        placed: Arc::new(|_| panic!("abandoning does not check placement")),
        clear: Arc::new(move || { called.fetch_add(1, Ordering::SeqCst); }),
    };

    let error = restore_abandon(anyhow::Error::new(RestoreError::RestoreSuperseded).context("during publish"), &hooks).unwrap_err();
    assert!(s3lite_errkit::has(&error, &RestoreError::RestoreSuperseded));
    assert_eq!(error.to_string(), "during publish");
    assert_eq!(clears.load(Ordering::SeqCst), 0);

    let error = restore_abandon(StorageError::FileNotFound.into(), &hooks).unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FileNotFound));
    assert_eq!(clears.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn staging_requires_a_request_and_an_authoritative_generation() {
    let set = offline_restore_set();
    let ctx = s3lite_ctx::Ctx::background();
    let options = ObjectOptions { version_id: VERSION.to_string(), ..Default::default() };
    let error = set.stage_restore(&ctx, "b", "dir/o", &options).await.err().expect("a missing restore request cannot be staged");
    assert_eq!(error.to_string(), RequestError::InvalidArgument.to_string());

    let mut options = options;
    options.transition.restore_request = Some(Arc::new(RestoreObjectRequest::default()));
    let error = set.stage_restore(&ctx, "b", "dir/o", &options).await.err().expect("offline drives have no readable generation");
    let quorum = s3lite_errkit::find::<_, InsufficientReadQuorum>(&error).expect("restore read quorum error");
    assert_eq!(quorum.bucket, "b");
    assert_eq!(quorum.object, "dir/o");
}

#[tokio::test]
async fn staging_rejects_a_malformed_version_before_reading_drives() {
    let mut set = offline_restore_set();
    set.get_disks = Arc::new(|| panic!("a malformed version cannot address any drive entry"));
    let mut options = ObjectOptions { version_id: "invalid-version".to_string(), ..Default::default() };
    options.transition.restore_request = Some(Arc::new(RestoreObjectRequest::default()));

    let error = set.stage_restore(&Ctx::background(), "bucket", "dir/object", &options)
        .await.err().expect("malformed restore version");
    let missing = s3lite_errkit::find::<_, VersionNotFound>(&error).expect("version not found");
    assert_eq!(missing.bucket, "bucket");
    assert_eq!(missing.object, "dir/object");
    assert_eq!(missing.version_id, "invalid-version");
}

#[tokio::test]
async fn restore_version_clears_the_attempt_when_staging_fails_before_locking() {
    let mut set = offline_restore_set();
    set.get_disks = Arc::new(|| panic!("a missing restore request cannot reach the drives"));
    let clears = Arc::new(AtomicUsize::new(0));
    let observed = clears.clone();
    let hooks = RestoreHooks {
        lock: Arc::new(|_| panic!("a staging failure must not take the object lock")),
        placed: Arc::new(|_| panic!("a staging failure must not start publication")),
        clear: Arc::new(move || { observed.fetch_add(1, Ordering::SeqCst); }),
    };
    let obj = ObjRef { bucket: "bucket", object: "dir/object" };
    let options = ObjectOptions { version_id: VERSION.to_string(), ..Default::default() };
    let error = set.restore_version(&Ctx::background(), obj, options, hooks).await.unwrap_err();
    assert_eq!(error.to_string(), RequestError::InvalidArgument.to_string());
    assert_eq!(clears.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn publication_releases_the_lock_before_clearing_an_attempt_that_could_not_commit() {
    let mut set = offline_restore_set();
    set.get_disks = Arc::new(|| panic!("placement rejection must prevent a generation read"));
    let steps = Arc::new(std::sync::Mutex::new(Vec::new()));
    let locked = steps.clone();
    let placed = steps.clone();
    let cleared = steps.clone();
    let hooks = RestoreHooks {
        lock: Arc::new(move |ctx| {
            locked.lock().unwrap().push("lock");
            let unlocked = locked.clone();
            let release: Box<dyn FnOnce() + Send> = Box::new(move || unlocked.lock().unwrap().push("unlock"));
            Box::pin(async move { Ok((LockContext { ctx, cancel: None }, release)) })
        }),
        placed: Arc::new(move |_| {
            placed.lock().unwrap().push("placed");
            Box::pin(async { Err(anyhow::anyhow!("placement unavailable")) })
        }),
        clear: Arc::new(move || cleared.lock().unwrap().push("clear")),
    };
    let state = RestoreStage { version_id: VERSION.to_string(), ..Default::default() };
    let options = ObjectOptions::default();
    let commit = RestoreCommit { obj: ObjRef { bucket: "b", object: "o" }, state: &state, options: &options, placed: &hooks.placed };

    let error = set.publish_staged(&s3lite_ctx::Ctx::background(), &commit, &hooks).await.unwrap_err();
    assert_eq!(error.to_string(), "placement unavailable");
    assert_eq!(*steps.lock().unwrap(), ["lock", "placed", "unlock", "clear"]);
}
