use super::{IAMEtcdStore, new_iam_etcd_store};
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_etcd::{EtcdClient, KvBackend, RawEvent, RawWatch};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
mod store_workflows;
mod revision_workflows;
mod credential_workflows;
mod cache_notifications;
mod policy_workflows;
mod batch_and_persistence;
mod group_workflows;
mod read_failures;
mod revocation_cleanup;
mod listing_boundaries;
mod store_refusals;
mod status_and_token_boundaries;
mod load_failures;
mod membership_lookup_failures;
mod stored_identity_records;
mod sts_mapping_failures;
mod record_write_failures;
mod revision_lock_failures;
mod kms_refusal;
mod shared_removals;

type KeyValues = BTreeMap<Vec<u8>, Vec<u8>>;

#[derive(Default)]
struct MemoryKv {
    records: Mutex<KeyValues>,
    writes: AtomicUsize,
    write_failure: Mutex<Option<(Vec<u8>, std::io::ErrorKind)>>,
    read_failure: Mutex<Option<(Vec<u8>, std::io::ErrorKind)>>,
    delete_failure: Mutex<Option<(Vec<u8>, std::io::ErrorKind)>>,
    next_lease: AtomicI64,
    leases: Mutex<HashSet<i64>>,
    watches: Mutex<VecDeque<anyhow::Result<Box<dyn RawWatch>>>>,
    watch_prefixes: Mutex<Vec<Vec<u8>>>,
    range_pause: Mutex<Option<PausedRange>>,
    lock_pause: Mutex<Option<Arc<RangePause>>>,
    lock_failure: Mutex<Option<std::io::ErrorKind>>,
}

struct PausedRange {
    key: Vec<u8>,
    prefix: bool,
    pause: Arc<RangePause>,
}

#[derive(Default)]
struct RangePause {
    captured: tokio::sync::Notify,
    resume: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl KvBackend for MemoryKv {
    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }

    async fn range(
        &self, key: Vec<u8>, prefix: bool, keys_only: bool,
    ) -> anyhow::Result<Vec<(Vec<u8>, Vec<u8>)>> {
        {
            let mut failure = self.read_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(target, _)| *target == key) {
                return Err(std::io::Error::from(failure.take().unwrap().1).into());
            }
        }
        let entries = self.records.lock().unwrap().iter()
            .filter(|(stored, _)| if prefix { stored.starts_with(&key) } else { **stored == key })
            .map(|(stored, value)| (stored.clone(), if keys_only { Vec::new() } else { value.clone() }))
            .collect();
        let pause = {
            let mut pause = self.range_pause.lock().unwrap();
            if pause.as_ref().is_some_and(|target| prefix == target.prefix && key == target.key) {
                pause.take().map(|target| target.pause)
            } else {
                None
            }
        };
        if let Some(pause) = pause {
            pause.captured.notify_one();
            pause.resume.notified().await;
        }
        Ok(entries)
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, lease: i64) -> anyhow::Result<()> {
        assert!(lease == 0 || self.leases.lock().unwrap().contains(&lease));
        {
            let mut failure = self.write_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(target, _)| *target == key) {
                return Err(std::io::Error::from(failure.take().unwrap().1).into());
            }
        }
        self.records.lock().unwrap().insert(key, value);
        self.writes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> anyhow::Result<()> {
        assert!(!prefix, "IAM deletes the indicated record");
        {
            let mut failure = self.delete_failure.lock().unwrap();
            if failure.as_ref().is_some_and(|(target, _)| *target == key) {
                return Err(std::io::Error::from(failure.take().unwrap().1).into());
            }
        }
        self.records.lock().unwrap().remove(&key);
        Ok(())
    }

    async fn grant(&self, ttl: i64) -> anyhow::Result<i64> {
        assert!(ttl > 0);
        let id = self.next_lease.fetch_add(1, Ordering::Relaxed) + 1;
        self.leases.lock().unwrap().insert(id);
        Ok(id)
    }

    async fn revoke(&self, lease: i64) -> anyhow::Result<()> {
        self.leases.lock().unwrap().remove(&lease);
        Ok(())
    }

    async fn keep_alive(&self, lease: i64) -> anyhow::Result<()> {
        anyhow::ensure!(self.leases.lock().unwrap().contains(&lease), "lease expired");
        Ok(())
    }

    async fn watch(&self, key_prefix: Vec<u8>) -> anyhow::Result<Box<dyn RawWatch>> {
        self.watch_prefixes.lock().unwrap().push(key_prefix);
        let next = self.watches.lock().unwrap().pop_front();
        match next {
            Some(script) => script,
            None => std::future::pending().await,
        }
    }

    async fn lock(&self, _: Vec<u8>, lease: i64) -> anyhow::Result<()> {
        anyhow::ensure!(self.leases.lock().unwrap().contains(&lease), "lock needs an active lease");
        if let Some(kind) = self.lock_failure.lock().unwrap().take() {
            return Err(std::io::Error::from(kind).into());
        }
        let pause = self.lock_pause.lock().unwrap().take();
        if let Some(pause) = pause {
            pause.captured.notify_one();
            pause.resume.notified().await;
        }
        Ok(())
    }
}

struct ScriptedWatch(VecDeque<anyhow::Result<Vec<RawEvent>>>);

#[async_trait::async_trait]
impl RawWatch for ScriptedWatch {
    async fn next(&mut self) -> anyhow::Result<Option<Vec<RawEvent>>> {
        self.0.pop_front().transpose()
    }
}

fn local_etcd() -> (IAMEtcdStore, Arc<MemoryKv>) {
    let app = Box::leak(Box::new(AppState::new()));
    etcd_in_app(app)
}

fn etcd_in_app(app: &'static AppState) -> (IAMEtcdStore, Arc<MemoryKv>) {
    let backend = Arc::new(MemoryKv::default());
    let client = EtcdClient::with_backend(backend.clone(), "tenant/");
    let store = new_iam_etcd_store(Arc::new(client), SRV_USERS_SYS_TYPE.to_owned(), AuthCtx::of(app));
    (store, backend)
}

#[tokio::test]
async fn etcd_identity_reload_uses_the_record_key_and_filters_tombstones() {
    let (store, _backend) = local_etcd();
    let api: &dyn IAMStorageAPI = &store;
    let ctx = Ctx::background();
    let key = get_user_identity_path("reader", REG_USER);
    let retired = get_user_identity_path("retired", REG_USER);
    let mut identity = UserIdentity::default();
    identity.credentials.secret_key = "local-test-key".into();
    identity.credentials.comment = "older identity description".into();
    api.save_iam_config(&ctx, &identity, &key, Vec::new()).await.unwrap();
    let tombstone = UserIdentity { deleted: true, ..Default::default() };
    api.save_iam_config(&ctx, &tombstone, &retired, Vec::new()).await.unwrap();

    let mut loaded = HashMap::new();
    api.load_users(&ctx, REG_USER, &mut loaded).await.unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded["reader"].credentials.access_key, "reader");
    assert_eq!(loaded["reader"].credentials.description, "older identity description");
    assert_eq!(api.load_secret_key(&ctx, "reader", REG_USER).await.unwrap(), "local-test-key");
    assert!(s3lite_errkit::has(&api.load_secret_key(&ctx, "retired", REG_USER).await.unwrap_err(), &IamError::NoSuchUser));

    api.delete_iam_config(&ctx, &key).await.unwrap();
    let error = api.load_user(&ctx, "reader", REG_USER, &mut loaded).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchUser));
}

#[tokio::test]
async fn etcd_bulk_reload_skips_corrupt_sts_records_and_reports_corrupt_regular_users() {
    let (store, _backend) = local_etcd();
    let ctx = Ctx::background();
    for kind in [STS_USER, REG_USER] {
        let valid_path = get_user_identity_path("active", kind);
        store.save_iam_config(&ctx, &UserIdentity::default(), &valid_path, Vec::new()).await.unwrap();
        let corrupt_path = get_user_identity_path("damaged", kind);
        store.client.put(&corrupt_path, b"{", None).await.unwrap();
    }

    let mut loaded = HashMap::new();
    store.load_users(&ctx, STS_USER, &mut loaded).await.unwrap();
    assert_eq!(loaded.keys().collect::<Vec<_>>(), ["active"]);
    let error = store.load_users(&ctx, REG_USER, &mut HashMap::new()).await.unwrap_err();
    assert!(error.downcast_ref::<serde_json::Error>().is_some(), "{error:#}");
}

#[tokio::test]
async fn etcd_group_and_policy_lists_keep_live_documents_and_ignore_tombstones() {
    let (store, _backend) = local_etcd();
    let ctx = Ctx::background();
    let live_group = GroupInfo { members: vec!["reader".to_owned()], ..Default::default() };
    let retired_group = GroupInfo { deleted: true, ..Default::default() };
    store.save_iam_config(&ctx, &live_group, &get_group_info_path("readers"), Vec::new()).await.unwrap();
    store.save_iam_config(&ctx, &retired_group, &get_group_info_path("retired"), Vec::new()).await.unwrap();

    let mut groups = HashMap::new();
    store.load_groups(&ctx, &mut groups).await.unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups["readers"].members, ["reader"]);

    let definition = serde_json::from_str(r#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::reports"
    }]}"#).unwrap();
    let live_policy = PolicyDoc { version: 1, policy: definition, ..Default::default() };
    let retired_policy = PolicyDoc { version: 1, deleted: true, ..Default::default() };
    store.save_iam_config(&ctx, &live_policy, &get_policy_doc_path("reports"), Vec::new()).await.unwrap();
    store.save_iam_config(&ctx, &retired_policy, &get_policy_doc_path("retired"), Vec::new()).await.unwrap();

    let mut docs = HashMap::new();
    store.load_policy_docs(&ctx, &mut docs).await.unwrap();
    assert_eq!(docs.len(), 1);
    assert_eq!(docs["reports"].policy, live_policy.policy);
    let error = store.load_policy_doc(&ctx, "retired", &mut docs).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &IamError::NoSuchPolicy));
}

#[tokio::test]
async fn etcd_store_watch_forwards_namespaced_changes_and_handles_a_closed_subscriber() {
    let (store, backend) = local_etcd();
    let key = get_user_identity_path("reader", REG_USER);
    let full_key = format!("tenant/{key}").into_bytes();
    let events = vec![RawEvent::Put(full_key.clone()), RawEvent::Delete(full_key)];
    let make_watch = || Box::new(ScriptedWatch(VecDeque::from([Ok(events.clone())]))) as Box<dyn RawWatch>;
    backend.watches.lock().unwrap().push_back(Ok(make_watch()));
    let (sender, mut receiver) = tokio::sync::mpsc::channel(2);
    assert!(store.watch_once(IAM_CONFIG_USERS_PREFIX, &sender).await.is_none());

    let created = receiver.try_recv().unwrap();
    assert!(created.is_created);
    assert_eq!(created.key_path, key);
    let removed = receiver.try_recv().unwrap();
    assert!(!removed.is_created);
    assert_eq!(removed.key_path, key);
    assert_eq!(backend.watch_prefixes.lock().unwrap().as_slice(), [format!("tenant/{IAM_CONFIG_USERS_PREFIX}").into_bytes()]);

    drop(receiver);
    backend.watches.lock().unwrap().push_back(Ok(make_watch()));
    assert!(store.watch_once(IAM_CONFIG_USERS_PREFIX, &sender).await.is_none());
}

#[tokio::test]
async fn etcd_store_watch_distinguishes_open_and_stream_errors() {
    let (store, backend) = local_etcd();
    let (sender, _receiver) = tokio::sync::mpsc::channel(1);
    backend.watches.lock().unwrap().push_back(Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into()));
    let error = store.watch_once(IAM_CONFIG_USERS_PREFIX, &sender).await.unwrap();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::ConnectionRefused);

    let watch = ScriptedWatch(VecDeque::from([Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset).into())]));
    backend.watches.lock().unwrap().push_back(Ok(Box::new(watch)));
    let error = store.watch_once(IAM_CONFIG_USERS_PREFIX, &sender).await.unwrap();
    assert_eq!(error.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::ConnectionReset);
}

#[tokio::test(start_paused = true)]
async fn the_public_etcd_watcher_recovers_from_a_disconnection_and_stops_on_cancellation() {
    let (store, backend) = local_etcd();
    let key = get_user_identity_path("reader", REG_USER);
    let event = RawEvent::Put(format!("tenant/{key}").into_bytes());
    let disconnected = std::io::Error::from(std::io::ErrorKind::ConnectionReset);
    let watch = ScriptedWatch(VecDeque::from([Ok(vec![event])]));
    {
        let mut scripts = backend.watches.lock().unwrap();
        scripts.push_back(Err(disconnected.into()));
        scripts.push_back(Ok(Box::new(watch)));
    }

    let ctx = Ctx::background().child();
    let storage: Arc<dyn IAMStorageAPI> = Arc::new(store);
    let watcher = storage.as_watcher().unwrap();
    let mut receiver = watcher.watch(&ctx, IAM_CONFIG_USERS_PREFIX);
    let timeout = std::time::Duration::from_secs(3);
    let update = tokio::time::timeout(timeout, receiver.recv()).await.unwrap().unwrap();
    assert!(update.is_created);
    assert_eq!(update.key_path, key);

    ctx.cancel();
    assert!(tokio::time::timeout(timeout, receiver.recv()).await.unwrap().is_none());
    assert!(backend.watch_prefixes.lock().unwrap().len() >= 2);
}
