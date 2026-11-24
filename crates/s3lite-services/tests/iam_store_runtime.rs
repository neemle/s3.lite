//! DOS-89 (upstream #317 variant, port-only): IAM writers hold `writeMu` across their storage awaits while every request
//! authenticates through the sync cache read lock. Before the fix `writeMu` was a `parking_lot` mutex: with as many
//! queued writers as the runtime has workers, each queued writer parked a worker thread on `writeMu`, and the holder,
//! suspended in storage I/O, could never be polled again (a deadlock of the whole runtime, authentication included).
//! The runtime here has two workers; the test runs it on its own thread under a watchdog, so a hang fails the test
//! instead of hanging the suite.

use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_etcd::cmd::{Options, ConfigError};
use s3lite_ports::cmd::iam_cache::{IamCache, new_iam_cache};
use s3lite_ports::ports::iam::{IAMStorageAPI, MappedPolicyKey};
use s3lite_services::cmd::*;
use s3lite_types::reloc::iam::{IamRevisionIndex, GroupInfo, IAMUserType, MappedPolicyMap, PolicyDoc, UserIdentity, UsersSysType};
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
    cache: Arc<parking_lot::RwLock<IamCache>>,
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
    fn cache_lock(&self) -> &Arc<parking_lot::RwLock<IamCache>> {
        &self.cache
    }
    fn get_users_sys_type(&self) -> UsersSysType {
        UsersSysType::default()
    }
    fn revision_index(&self) -> Arc<IamRevisionIndex> {
        Arc::new(IamRevisionIndex::default())
    }
    async fn load_policy_doc(&self, _ctx: &Ctx, _policy: &str, _m: &mut HashMap<String, PolicyDoc>) -> anyhow::Result<()> {
        unsupported("loadPolicyDoc")
    }
    async fn load_policy_doc_with_retry(&self, _ctx: &Ctx, _policy: &str, _m: &mut HashMap<String, PolicyDoc>, _retries: i64) -> anyhow::Result<()> {
        unsupported("loadPolicyDocWithRetry")
    }
    async fn load_policy_docs(&self, _ctx: &Ctx, _m: &mut HashMap<String, PolicyDoc>) -> anyhow::Result<()> {
        unsupported("loadPolicyDocs")
    }
    async fn load_user(&self, _ctx: &Ctx, _user: &str, _t: IAMUserType, _m: &mut HashMap<String, UserIdentity>) -> anyhow::Result<()> {
        unsupported("loadUser")
    }
    async fn load_secret_key(&self, _ctx: &Ctx, _user: &str, _t: IAMUserType) -> anyhow::Result<String> {
        unsupported("loadSecretKey")
    }
    async fn load_users(&self, _ctx: &Ctx, _t: IAMUserType, _m: &mut HashMap<String, UserIdentity>) -> anyhow::Result<()> {
        unsupported("loadUsers")
    }
    async fn load_group(&self, _ctx: &Ctx, _group: &str, _m: &mut HashMap<String, GroupInfo>) -> anyhow::Result<()> {
        unsupported("loadGroup")
    }
    async fn load_groups(&self, _ctx: &Ctx, _m: &mut HashMap<String, GroupInfo>) -> anyhow::Result<()> {
        unsupported("loadGroups")
    }
    async fn load_mapped_policy(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _m: &MappedPolicyMap) -> anyhow::Result<()> {
        unsupported("loadMappedPolicy")
    }
    async fn load_mapped_policy_with_retry(&self, _ctx: &Ctx, _key: MappedPolicyKey<'_>, _m: &MappedPolicyMap, _retries: i64) -> anyhow::Result<()> {
        unsupported("loadMappedPolicyWithRetry")
    }
    async fn load_mapped_policies(&self, _ctx: &Ctx, _t: IAMUserType, _is_group: bool, _m: &MappedPolicyMap) -> anyhow::Result<()> {
        unsupported("loadMappedPolicies")
    }
    async fn save_iam_config(&self, _ctx: &Ctx, _item: &(dyn Any + Send + Sync), _path: &str, _opts: Vec<Options>) -> anyhow::Result<()> {
        tokio::time::sleep(SLOW_SAVE).await;
        self.saves.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    async fn load_iam_config(&self, _ctx: &Ctx, _item: &mut (dyn Any + Send + Sync), _path: &str) -> anyhow::Result<()> {
        // No stored revision yet: the revision loader treats "not found" as an empty record.
        Err(anyhow::Error::new(ConfigError::NotFound))
    }
    async fn delete_iam_config(&self, _ctx: &Ctx, _path: &str) -> anyhow::Result<()> {
        unsupported("deleteIAMConfig")
    }
}

fn store_over(storage: Arc<SlowStorage>) -> Arc<IAMStoreSys> {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    Arc::new(IAMStoreSys { iam_storage_api: storage, write_mu: Default::default(), group: None, policy: None, auth: AuthCtx::of(state) })
}

/// What one run of the scenario saw: the saves that reached storage and the writers that succeeded.
struct Outcome {
    saves: usize,
    written: usize,
    reads: usize,
    first_error: Option<String>,
}

/// The members of the group must be regular users of the cache.
fn seed_cache_users(storage: &SlowStorage) {
    let mut cache = storage.cache.write();
    for i in 0..WRITERS {
        cache.iam_users_map.insert(format!("user-{i}"), UserIdentity::default());
    }
}

fn spawn_writers(store: &Arc<IAMStoreSys>) -> Vec<tokio::task::JoinHandle<Result<(), String>>> {
    (0..WRITERS)
        .map(|i| {
            let store = store.clone();
            tokio::spawn(async move { store.add_users_to_group(&Ctx::background(), "admins", vec![format!("user-{i}")]).await.map(|_| ()).map_err(|error| format!("{error:#}")) })
        })
        .collect()
}

async fn authenticate_in_a_loop(store: Arc<IAMStoreSys>) -> usize {
    let mut reads = 0;
    for _ in 0..300 {
        let (_, found) = store.get_user("nobody");
        assert!(!found);
        reads += 1;
        tokio::task::yield_now().await;
    }
    reads
}

fn spawn_readers(store: &Arc<IAMStoreSys>) -> Vec<tokio::task::JoinHandle<usize>> {
    (0..READERS).map(|_| tokio::spawn(authenticate_in_a_loop(store.clone()))).collect()
}

async fn join_writers(writers: Vec<tokio::task::JoinHandle<Result<(), String>>>) -> (usize, Option<String>) {
    let (mut written, mut first_error) = (0, None);
    for w in writers {
        match w.await.expect("writer task") {
            Ok(()) => written += 1,
            Err(error) => first_error = first_error.or(Some(error)),
        }
    }
    (written, first_error)
}

async fn join_readers(readers: Vec<tokio::task::JoinHandle<usize>>) -> usize {
    let mut reads = 0;
    for reader in readers {
        reads += reader.await.expect("reader task");
    }
    reads
}

/// WRITERS concurrent AddUsersToGroup calls (each waits `SLOW_SAVE` in storage) while READERS tasks authenticate in a loop.
async fn scenario() -> Outcome {
    let storage = Arc::new(SlowStorage { cache: Arc::new(parking_lot::RwLock::new(new_iam_cache())), saves: AtomicUsize::new(0) });
    seed_cache_users(&storage);
    let store = store_over(storage.clone());
    let writers = spawn_writers(&store);
    let readers = spawn_readers(&store);
    let (written, first_error) = join_writers(writers).await;
    let reads = join_readers(readers).await;
    Outcome { saves: storage.saves.load(Ordering::SeqCst), written, reads, first_error }
}

/// Runs `scenario` on a fresh two-worker runtime in its own thread and waits for it at most `WATCHDOG`.
fn run_under_watchdog() -> Option<Outcome> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(WORKERS).enable_all().build().expect("runtime");
        let _ = sender.send(rt.block_on(scenario()));
    });
    receiver.recv_timeout(WATCHDOG).ok()
}

#[test]
fn queued_iam_writers_and_authenticating_readers_do_not_deadlock_the_runtime() {
    let out = run_under_watchdog().unwrap_or_else(|| panic!("the runtime deadlocked: {WRITERS} writers and {READERS} readers on {WORKERS} workers"));
    assert_eq!(out.reads, READERS * 300, "every authentication was answered");
    assert!(out.written > 0, "writers made progress: {:?}", out.first_error);
    assert!(out.saves >= out.written, "every successful write reached storage: {} saves for {} writes", out.saves, out.written);
}

/// A writer that cannot get the cache within the patience of the lock waits for it on its own thread when the runtime has
/// no other thread to hand its slot to (a runtime of one thread cannot use `block_in_place`).
#[test]
fn a_writer_on_a_runtime_of_one_thread_waits_for_the_readers_that_hold_the_cache() {
    let storage = Arc::new(SlowStorage { cache: Arc::new(parking_lot::RwLock::new(new_iam_cache())), saves: AtomicUsize::new(0) });
    let store = store_over(storage.clone());
    let cache = storage.cache.clone();
    let (held, holding) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let _read = cache.read();
        held.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    });
    holding.recv().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let _write = store.lock().await;
    });
    reader.join().unwrap();
}
