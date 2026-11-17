//! DOS-89 (upstream #317 variant, port-only): IAM writers hold `writeMu` across their storage awaits while every request
//! authenticates through the sync cache read lock. Before the fix `writeMu` was a `parking_lot` mutex: with as many
//! queued writers as the runtime has workers, each queued writer parked a worker thread on `writeMu`, and the holder,
//! suspended in storage I/O, could never be polled again (a deadlock of the whole runtime, authentication included).
//! The runtime here has two workers; the test runs it on its own thread under a watchdog, so a hang fails the test
//! instead of hanging the suite.
#![allow(non_snake_case)]
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::{options, ConfigError};
use s3lite_ports::cmd::iam_cache::{iamCache, newIamCache};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_services::cmd::*;
use s3lite_types::reloc::iam::{iamRevisionIndex, GroupInfo, IAMUserType, MappedPolicyMap, PolicyDoc, UserIdentity, UsersSysType};
use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const WORKERS: usize = 2;
const WRITERS: usize = 8;
const READERS: usize = 6;
const SLOW_SAVE: Duration = Duration::from_millis(150);
const WATCHDOG: Duration = Duration::from_secs(30);

/// A storage whose writes take `SLOW_SAVE` of pure waiting (a timer, so finishing needs a free worker to poll the task).
struct SlowStorage {
    cache: Arc<parking_lot::RwLock<iamCache>>,
    saves: AtomicUsize,
}

fn unsupported<T>(what: &str) -> anyhow::Result<T> {
    Err(anyhow::anyhow!("SlowStorage does not implement {what}"))
}

#[async_trait]
impl IAMStorageAPI for SlowStorage {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn cacheLock(&self) -> &Arc<parking_lot::RwLock<iamCache>> {
        &self.cache
    }
    fn getUsersSysType(&self) -> UsersSysType {
        UsersSysType::default()
    }
    fn revisionIndex(&self) -> Arc<iamRevisionIndex> {
        Arc::new(iamRevisionIndex::default())
    }
    async fn loadPolicyDoc(&self, _ctx: &Ctx, _policy: &str, _m: &mut HashMap<String, PolicyDoc>) -> anyhow::Result<()> {
        unsupported("loadPolicyDoc")
    }
    async fn loadPolicyDocWithRetry(&self, _ctx: &Ctx, _policy: &str, _m: &mut HashMap<String, PolicyDoc>, _retries: i64) -> anyhow::Result<()> {
        unsupported("loadPolicyDocWithRetry")
    }
    async fn loadPolicyDocs(&self, _ctx: &Ctx, _m: &mut HashMap<String, PolicyDoc>) -> anyhow::Result<()> {
        unsupported("loadPolicyDocs")
    }
    async fn loadUser(&self, _ctx: &Ctx, _user: &str, _t: IAMUserType, _m: &mut HashMap<String, UserIdentity>) -> anyhow::Result<()> {
        unsupported("loadUser")
    }
    async fn loadSecretKey(&self, _ctx: &Ctx, _user: &str, _t: IAMUserType) -> anyhow::Result<String> {
        unsupported("loadSecretKey")
    }
    async fn loadUsers(&self, _ctx: &Ctx, _t: IAMUserType, _m: &mut HashMap<String, UserIdentity>) -> anyhow::Result<()> {
        unsupported("loadUsers")
    }
    async fn loadGroup(&self, _ctx: &Ctx, _group: &str, _m: &mut HashMap<String, GroupInfo>) -> anyhow::Result<()> {
        unsupported("loadGroup")
    }
    async fn loadGroups(&self, _ctx: &Ctx, _m: &mut HashMap<String, GroupInfo>) -> anyhow::Result<()> {
        unsupported("loadGroups")
    }
    async fn loadMappedPolicy(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _m: &MappedPolicyMap) -> anyhow::Result<()> {
        unsupported("loadMappedPolicy")
    }
    async fn loadMappedPolicyWithRetry(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _m: &MappedPolicyMap, _retries: i64) -> anyhow::Result<()> {
        unsupported("loadMappedPolicyWithRetry")
    }
    async fn loadMappedPolicies(&self, _ctx: &Ctx, _t: IAMUserType, _isGroup: bool, _m: &MappedPolicyMap) -> anyhow::Result<()> {
        unsupported("loadMappedPolicies")
    }
    async fn saveIAMConfig(&self, _ctx: &Ctx, _item: &(dyn Any + Send + Sync), _path: &str, _opts: Vec<options>) -> anyhow::Result<()> {
        tokio::time::sleep(SLOW_SAVE).await;
        self.saves.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    async fn loadIAMConfig(&self, _ctx: &Ctx, _item: &mut (dyn Any + Send + Sync), _path: &str) -> anyhow::Result<()> {
        // No stored revision yet: the revision loader treats "not found" as an empty record.
        Err(anyhow::Error::new(ConfigError::NotFound))
    }
    async fn deleteIAMConfig(&self, _ctx: &Ctx, _path: &str) -> anyhow::Result<()> {
        unsupported("deleteIAMConfig")
    }
    async fn listIAMConfigPaths(&self, _ctx: &Ctx) -> anyhow::Result<Vec<String>> {
        unsupported("listIAMConfigPaths")
    }
}

fn store_over(storage: Arc<SlowStorage>) -> Arc<IAMStoreSys> {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    Arc::new(IAMStoreSys { IAMStorageAPI: storage, writeMu: Default::default(), group: None, policy: None, auth: AuthCtx::of(state) })
}

/// What one run of the scenario saw: the saves that reached storage and the writers that succeeded.
struct Outcome {
    saves: usize,
    written: usize,
    reads: usize,
    first_error: Option<String>,
}

/// WRITERS concurrent AddUsersToGroup calls (each waits `SLOW_SAVE` in storage) while READERS tasks authenticate in a loop.
async fn scenario() -> Outcome {
    let storage = Arc::new(SlowStorage { cache: Arc::new(parking_lot::RwLock::new(newIamCache())), saves: AtomicUsize::new(0) });
    {
        // The members of the group must be regular users of the cache.
        let mut cache = storage.cache.write();
        for i in 0..WRITERS {
            cache.iamUsersMap.insert(format!("user-{i}"), UserIdentity::default());
        }
    }
    let store = store_over(storage.clone());
    let writers: Vec<_> = (0..WRITERS)
        .map(|i| {
            let store = store.clone();
            tokio::spawn(async move { store.AddUsersToGroup(&Ctx::background(), "admins", vec![format!("user-{i}")]).await.map(|_| ()).map_err(|e| format!("{e:#}")) })
        })
        .collect();
    let readers: Vec<_> = (0..READERS)
        .map(|_| {
            let store = store.clone();
            tokio::spawn(async move {
                let mut reads = 0;
                for _ in 0..300 {
                    let (_, found) = store.GetUser("nobody");
                    assert!(!found);
                    reads += 1;
                    tokio::task::yield_now().await;
                }
                reads
            })
        })
        .collect();
    let (mut written, mut first_error) = (0, None);
    for w in writers {
        match w.await.expect("writer task") {
            Ok(()) => written += 1,
            Err(e) => first_error = first_error.or(Some(e)),
        }
    }
    let mut reads = 0;
    for r in readers {
        reads += r.await.expect("reader task");
    }
    Outcome { saves: storage.saves.load(Ordering::SeqCst), written, reads, first_error }
}

/// Runs `scenario` on a fresh two-worker runtime in its own thread and waits for it at most `WATCHDOG`.
fn run_under_watchdog() -> Option<Outcome> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(WORKERS).enable_all().build().expect("runtime");
        let _ = tx.send(rt.block_on(scenario()));
    });
    rx.recv_timeout(WATCHDOG).ok()
}

#[test]
fn queued_iam_writers_and_authenticating_readers_do_not_deadlock_the_runtime() {
    let out = run_under_watchdog().unwrap_or_else(|| panic!("the runtime deadlocked: {WRITERS} writers and {READERS} readers on {WORKERS} workers"));
    assert_eq!(out.reads, READERS * 300, "every authentication was answered");
    assert!(out.written > 0, "writers made progress: {:?}", out.first_error);
    assert!(out.saves >= out.written, "every successful write reached storage: {} saves for {} writes", out.saves, out.written);
}
