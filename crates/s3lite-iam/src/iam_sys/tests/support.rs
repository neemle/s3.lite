use crate::iam_sys::{IAMSys, LDAP_USERS_SYS_TYPE, SRV_USERS_SYS_TYPE, iam_system, new_iam_handle, new_iam_sys_with};
use crate::{AppState, AuthCtx, AuthPorts, IAMStoreSys, new_iam_etcd_store};
use crate::internal::auth;
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_etcd::{EtcdClient, KvBackend, RawEvent, RawWatch};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

type Records = BTreeMap<Vec<u8>, Vec<u8>>;

#[derive(Default)]
struct MemoryDirectoryRecords {
    records: Mutex<Records>,
    leases: AtomicI64,
    watch_events: Mutex<Option<mpsc::Receiver<Vec<RawEvent>>>>,
    released: Arc<AtomicBool>,
}

struct MemoryDirectoryWatch(mpsc::Receiver<Vec<RawEvent>>, Arc<AtomicBool>);

// Tells the test that the store watch was released, which is what ends the IAM config watch.
impl Drop for MemoryDirectoryWatch {
    fn drop(&mut self) {
        self.1.store(true, Ordering::Relaxed);
    }
}

#[async_trait::async_trait]
impl RawWatch for MemoryDirectoryWatch {
    async fn next(&mut self) -> Result<Option<Vec<RawEvent>>> {
        Ok(self.0.recv().await)
    }
}

#[async_trait::async_trait]
impl KvBackend for MemoryDirectoryRecords {
    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }

    async fn range(
        &self, key: Vec<u8>, prefix: bool, keys_only: bool,
    ) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        let records = self.records.lock().unwrap();
        let keys = records.iter().filter(|(stored, _)| {
            if prefix { stored.starts_with(&key) } else { **stored == key }
        });
        Ok(keys.map(|(stored, value)| {
            let value = if keys_only { Vec::new() } else { value.clone() };
            (stored.clone(), value)
        }).collect())
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, _: i64) -> Result<()> {
        self.records.lock().unwrap().insert(key, value);
        Ok(())
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> Result<()> {
        assert!(!prefix, "IAM deletes the named record");
        self.records.lock().unwrap().remove(&key);
        Ok(())
    }

    async fn grant(&self, ttl: i64) -> Result<i64> {
        assert!(ttl > 0);
        Ok(self.leases.fetch_add(1, Ordering::Relaxed) + 1)
    }

    async fn revoke(&self, _: i64) -> Result<()> {
        Ok(())
    }

    async fn keep_alive(&self, _: i64) -> Result<()> {
        Ok(())
    }

    async fn watch(&self, prefix: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        let events = self.watch_events.lock().unwrap().take();
        match events {
            Some(events) => {
                assert_eq!(prefix, format!("test/{}", crate::IAM_CONFIG_PREFIX).into_bytes());
                Ok(Box::new(MemoryDirectoryWatch(events, self.released.clone())))
            }
            None => std::future::pending().await,
        }
    }

    async fn lock(&self, _: Vec<u8>, lease: i64) -> Result<()> {
        assert!(lease > 0);
        Ok(())
    }
}

pub(super) fn local_iam() -> IAMSys {
    let app = Box::leak(Box::new(AppState::new()));
    let iam = new_iam_sys_with(AuthCtx::of(app));
    *iam.auth.active_cred().write() = auth::create_credentials("unit-root", "unit-iam-signing-key").unwrap();
    iam
}

pub(super) async fn stored_iam() -> IAMSys {
    stored_iam_for(LDAP_USERS_SYS_TYPE).await
}

pub(super) async fn stored_iam_for(users: &str) -> IAMSys {
    iam_over_client(memory_client(), users).await
}

pub(super) async fn iam_over_client(client: Arc<EtcdClient>, users: &str) -> IAMSys {
    let iam = iam_before_first_load(client, users);
    iam.load(&Ctx::background(), true).await.unwrap();
    iam
}

pub(super) fn iam_before_first_load(client: Arc<EtcdClient>, users: &str) -> IAMSys {
    let iam = local_iam();
    attach_store(&iam, client, users);
    iam
}

fn memory_client() -> Arc<EtcdClient> {
    let backend = Arc::new(MemoryDirectoryRecords::default());
    Arc::new(EtcdClient::with_backend(backend, "test/"))
}

// The client, the sender of its watch events, and the flag set once its watch is released.
pub(super) fn memory_client_with_watch() -> (Arc<EtcdClient>, mpsc::Sender<Vec<RawEvent>>, Arc<AtomicBool>) {
    let (sender, receiver) = mpsc::channel(2);
    let backend = MemoryDirectoryRecords { watch_events: Mutex::new(Some(receiver)), ..Default::default() };
    let released = backend.released.clone();
    (Arc::new(EtcdClient::with_backend(Arc::new(backend), "test/")), sender, released)
}

fn attach_store(iam: &IAMSys, client: Arc<EtcdClient>, users: &str) {
    iam.set_users_sys_type(users.to_owned());
    let storage = new_iam_etcd_store(client, users.to_owned(), iam.auth);
    let store = IAMStoreSys {
        auth: iam.auth,
        iam_storage_api: Arc::new(storage),
        write_mu: Default::default(),
        group: None,
        policy: None,
    };
    *iam.store.write() = Some(Arc::new(store));
}

pub(crate) async fn app_with_memory_iam() -> (&'static AppState, Arc<IAMSys>) {
    let app = Box::leak(Box::new(AppState::new()));
    let auth = AuthCtx::of(app);
    *auth.active_cred().write() = auth::create_credentials("unit-root", "unit-iam-signing-key").unwrap();
    *app.iam.iam_sys.write() = Some(new_iam_handle(auth));
    let iam = iam_system(&app.iam);
    attach_store(&iam, memory_client(), SRV_USERS_SYS_TYPE.get());
    iam.load(&Ctx::background(), true).await.unwrap();
    (app, iam)
}

pub(super) fn stored_client(iam: &IAMSys) -> Arc<EtcdClient> {
    let store = iam.store();
    store.iam_storage_api.as_any().downcast_ref::<crate::IAMEtcdStore>().unwrap().client.clone()
}

// The same records, but able to refuse writes: a storage outage in the middle of an IAM write.
#[derive(Default)]
pub(super) struct OutageRecords {
    records: Mutex<Records>,
    leases: AtomicI64,
    pub(super) refusing: AtomicBool,
    pub(super) refusing_reads: AtomicBool,
    pub(super) refusing_deletes: AtomicBool,
}

#[async_trait::async_trait]
impl KvBackend for OutageRecords {
    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }

    async fn range(&self, key: Vec<u8>, prefix: bool, keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        if self.refusing_reads.load(Ordering::Relaxed) {
            return Err(anyhow::anyhow!("etcd read unavailable"));
        }
        let records = self.records.lock().unwrap();
        Ok(records
            .iter()
            .filter(|(stored, _)| if prefix { stored.starts_with(&key) } else { **stored == key })
            .map(|(stored, value)| (stored.clone(), if keys_only { Vec::new() } else { value.clone() }))
            .collect())
    }

    async fn put(&self, key: Vec<u8>, value: Vec<u8>, _: i64) -> Result<()> {
        if self.refusing.load(Ordering::Relaxed) {
            return Err(anyhow::anyhow!("etcd write unavailable"));
        }
        self.records.lock().unwrap().insert(key, value);
        Ok(())
    }

    async fn delete(&self, key: Vec<u8>, prefix: bool) -> Result<()> {
        assert!(!prefix, "IAM deletes the named record");
        if self.refusing_deletes.load(Ordering::Relaxed) {
            return Err(anyhow::anyhow!("etcd write unavailable"));
        }
        self.records.lock().unwrap().remove(&key);
        Ok(())
    }

    async fn grant(&self, ttl: i64) -> Result<i64> {
        assert!(ttl > 0);
        Ok(self.leases.fetch_add(1, Ordering::Relaxed) + 1)
    }

    async fn revoke(&self, _: i64) -> Result<()> {
        Ok(())
    }

    async fn keep_alive(&self, _: i64) -> Result<()> {
        Ok(())
    }

    async fn watch(&self, _: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        std::future::pending().await
    }

    async fn lock(&self, _: Vec<u8>, lease: i64) -> Result<()> {
        assert!(lease > 0);
        Ok(())
    }
}

pub(super) fn outage_client() -> (Arc<EtcdClient>, Arc<OutageRecords>) {
    let records = Arc::new(OutageRecords::default());
    (Arc::new(EtcdClient::with_backend(records.clone(), "test/")), records)
}
