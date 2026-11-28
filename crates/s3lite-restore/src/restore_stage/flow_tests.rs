use super::super::drive_tests::{Check, Rename, RestoreDrive};
use super::super::tier_tests::{REMOTE_NAME, REMOTE_VERSION, ReadOnlyTier, TIER};
use super::*;
use s3lite_ports::ports::storage::StorageAPI;
use tokio::sync::oneshot;

const BUCKET: &str = "archive";
const OBJECT: &str = "reports/summary";
const OLD_DIR: &str = "973f828f-d175-426d-a09d-56d2bcfb5810";
const PAYLOAD: &[u8] = b"abcdefghijABCDEFGHIJKLMNOPQRST";
const REQUEST_DATE: &str = "2026-11-28T09:00:00Z";

struct RestoreSet {
    set: ErasureObjects,
    drives: [Arc<RestoreDrive>; 4],
    partial: Arc<Mutex<Vec<PartialOperation>>>,
}

fn stored_version() -> FileInfo {
    let mut file = FileInfo {
        volume: BUCKET.into(),
        name: OBJECT.into(),
        data_dir: OLD_DIR.into(),
        mod_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        transition_tier: TIER.into(),
        transitioned_obj_name: REMOTE_NAME.into(),
        transition_version_id: REMOTE_VERSION.into(),
        ..staged_version()
    };
    file.metadata
        .insert(xhttp::AMZ_RESTORE.into(), "ongoing-request=\"true\"".into());
    file.metadata
        .insert(RESTORE_ATTEMPT_KEY.into(), "current-restore".into());
    file
}

impl RestoreSet {
    fn new(file: &FileInfo, drives: [(Rename, Check, &str); 4]) -> Self {
        let mut drives = drives.into_iter();
        let drives = std::array::from_fn(|index| {
            let (rename, check, old) = drives.next().unwrap();
            let mut entry = file.clone();
            entry.erasure.index = entry.erasure.distribution[index];
            Arc::new(RestoreDrive::new(entry, rename, check, old))
        });
        let mut set = offline_restore_set();
        let backing_drives = drives.clone();
        set.get_disks = Arc::new(move || {
            backing_drives
                .iter()
                .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
                .collect()
        });
        let partial = Arc::new(Mutex::new(Vec::new()));
        let queue = partial.clone();
        let observe: Box<dyn Fn(PartialOperation) + Send + Sync> = Box::new(move |operation| {
            queue.lock().unwrap().push(operation);
        });
        set.deps.heal.mrf_partial_op_hook.store(Some(Arc::new(observe)));
        Self { set, drives, partial }
    }

    fn healthy(file: &FileInfo) -> Self {
        Self::new(file, std::array::from_fn(|_| (Rename::Publish, Check::CheckFiles, "")))
    }

    fn install_tier(&self, bytes: Option<&'static [u8]>) {
        self.set.deps.tiers.tier_config_mgr.svc_set(Some(Arc::new(ReadOnlyTier {
            bytes,
            length: PAYLOAD.len() as i64,
        })));
    }

    fn assert_queued_for_heal(&self) {
        let queued = self.partial.lock().unwrap();
        assert_eq!(queued.len(), 1, "restore queues one partial operation");
        let operation = &queued[0];
        assert_eq!(
            (&*operation.bucket, &*operation.object, &*operation.version_id),
            (BUCKET, OBJECT, VERSION)
        );
    }

    async fn stage(&self, ctx: &Ctx, options: &ObjectOptions) -> anyhow::Result<RestoreStage> {
        self.set.stage_restore(ctx, BUCKET, OBJECT, options).await
    }

    async fn commit(
        &self,
        ctx: &Ctx,
        stage: &RestoreStage,
        options: &ObjectOptions,
        placed: &RestorePlacedFn,
    ) -> (Option<RestorePublication>, Option<anyhow::Error>) {
        let commit = RestoreCommit {
            obj: restore_object(),
            state: stage,
            options,
            placed,
        };
        self.set.commit_restore(ctx, &commit).await
    }

    async fn restore(&self, options: ObjectOptions, hooks: RestoreHooks) -> anyhow::Result<()> {
        self.set
            .restore_version(&Ctx::background(), restore_object(), options, hooks)
            .await
    }
}

fn restore_options() -> ObjectOptions {
    ObjectOptions {
        version_id: VERSION.into(),
        transition: TransitionOptions {
            restore_request: Some(Arc::new(RestoreObjectRequest {
                days: 2,
                ..Default::default()
            })),
            attempt: Some(Arc::new(RestoreAttempt {
                id: "current-restore".into(),
                version_id: VERSION.into(),
                ..Default::default()
            })),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn restore_object() -> ObjRef<'static> {
    ObjRef {
        bucket: BUCKET,
        object: OBJECT,
    }
}

fn take_test_lock(
    ctx: Ctx,
) -> futures::future::BoxFuture<'static, anyhow::Result<(LockContext, Box<dyn FnOnce() + Send>)>> {
    let release: Box<dyn FnOnce() + Send> = Box::new(|| {});
    Box::pin(async move { Ok((LockContext { ctx, cancel: None }, release)) })
}

fn publishing_hooks() -> RestoreHooks {
    RestoreHooks {
        lock: Arc::new(take_test_lock),
        placed: Arc::new(|_| Box::pin(async { Ok(()) })),
        clear: Arc::new(|| panic!("publication already owns the attempt")),
    }
}

fn assert_unpublished_parts(drives: &[Arc<RestoreDrive>; 4]) {
    for drive in drives {
        let paths = drive.staged_paths();
        assert_eq!(paths.len(), 2, "both parts are staged before locking");
        assert!(paths[0].ends_with("/part.1") && paths[1].ends_with("/part.2"));
        assert!(drive.renamed().is_empty(), "the lock precedes publication");
    }
}

fn assert_committed_shard(drive: &RestoreDrive, index: usize, published_dir: &str, tmp: &str) {
    let metadata = drive.metadata();
    assert_eq!(metadata.data_dir, published_dir);
    assert_eq!(metadata.erasure.index, index);
    let restore = metadata.metadata.get(xhttp::AMZ_RESTORE).unwrap();
    assert!(restore.starts_with("ongoing-request=\"false\""), "{restore}");
    assert_eq!(metadata.metadata[xhttp::AMZ_RESTORE_EXPIRY_DAYS], "2");
    assert_eq!(metadata.metadata[xhttp::AMZ_RESTORE_REQUEST_DATE], REQUEST_DATE);
    let renamed = drive.renamed();
    assert_eq!(renamed.len(), 1);
    assert_eq!(
        drive.removed(),
        [
            (BUCKET.to_string(), format!("{OBJECT}/{OLD_DIR}")),
            (tmp.to_string(), renamed[0].clone()),
        ]
    );
    assert!(drive.staged_paths().is_empty());
}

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

fn signal_lock_release(skip: usize) -> (RestoreLockFn, oneshot::Receiver<()>) {
    let (tx, rx) = oneshot::channel();
    let attempts = AtomicUsize::new(0);
    let tx = Mutex::new(Some(tx));
    let lock: RestoreLockFn = Arc::new(move |ctx| {
        if attempts.fetch_add(1, Ordering::SeqCst) < skip {
            return take_test_lock(ctx);
        }
        let tx = tx.lock().unwrap().take().expect("one retry is scheduled");
        let unlock: Box<dyn FnOnce() + Send> = Box::new(move || tx.send(()).unwrap());
        Box::pin(async move { Ok((LockContext { ctx, cancel: None }, unlock)) })
    });
    (lock, rx)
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

fn newer_attempt_on(drive: &RestoreDrive) -> FileInfo {
    let mut metadata = drive.metadata();
    metadata
        .metadata
        .insert(RESTORE_ATTEMPT_KEY.into(), "unseen-restore".into());
    metadata
}

fn restore_with_returning_drive() -> RestoreSet {
    let fixture = RestoreSet::new(
        &stored_version(),
        [
            (Rename::Publish, Check::CheckFiles, ""),
            (Rename::Refuse, Check::CheckFiles, ""),
            (Rename::Refuse, Check::CheckFiles, ""),
            (Rename::Publish, Check::CheckFiles, ""),
        ],
    );
    fixture.install_tier(Some(PAYLOAD));
    fixture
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
