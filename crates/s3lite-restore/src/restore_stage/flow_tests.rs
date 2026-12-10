use super::super::drive_tests::{Check, Rename, RestoreDrive};
use super::super::tier_tests::{REMOTE_NAME, REMOTE_VERSION, ReadOnlyTier, TIER};
use super::*;
use s3lite_ports::ports::storage::StorageAPI;
use tokio::sync::oneshot;

#[path = "flow_tests/staged_restore_flows.rs"]
mod staged_restore_flows;
#[path = "flow_tests/rename_quorum_retries.rs"]
mod rename_quorum_retries;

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
