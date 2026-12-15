//! Doubles of the services a configuration reload reaches.
use anyhow::{Result, anyhow};
use s3lite_config_svc::cmd::{AppState, ExpiryFigures, ExpiryStateHandle, HubAny, TransitionStateHandle};
use s3lite_config_svc::internal::config::{self, dns};
use s3lite_etcd::{EtcdClient, KvBackend, RawWatch};
use s3lite_kernel::domain::kernel::set;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

pub(super) fn settings_with(subsystem: &str, key: &str, value: &str) -> config::Config {
    let mut cfg = config::Config::default();
    cfg.entry(subsystem.into()).or_default().entry(config::DEFAULT.into()).or_default().set(key, value);
    cfg
}

#[derive(Default)]
pub(super) struct WorkerCount(pub(super) AtomicI32);

impl HubAny for WorkerCount {
    fn hub_as_any(&self) -> &dyn std::any::Any { self }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> { self }
}

impl ExpiryStateHandle for WorkerCount {
    fn figures(&self) -> ExpiryFigures {
        ExpiryFigures { workers: self.0.load(Ordering::SeqCst), ..Default::default() }
    }

    fn set_worker_count(self: Arc<Self>, worker_count: i32) {
        self.0.store(worker_count, Ordering::SeqCst);
    }
}

impl TransitionStateHandle for WorkerCount {
    fn pending_tasks(&self) -> usize { 0 }
    fn active_tasks(&self) -> i64 { 0 }
    fn missed_immediate_tasks(&self) -> i64 { 0 }

    fn set_worker_count(self: Arc<Self>, worker_count: i32) {
        self.0.store(worker_count, Ordering::SeqCst);
    }
}

pub(super) struct Silent;

#[async_trait::async_trait]
impl KvBackend for Silent {
    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }
    async fn range(&self, _key: Vec<u8>, _prefix: bool, _keys_only: bool) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
        Err(anyhow!("silent"))
    }
    async fn put(&self, _key: Vec<u8>, _value: Vec<u8>, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn delete(&self, _key: Vec<u8>, _prefix: bool) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn grant(&self, _ttl: i64) -> Result<i64> {
        Err(anyhow!("silent"))
    }
    async fn revoke(&self, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn keep_alive(&self, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
    async fn watch(&self, _prefix: Vec<u8>) -> Result<Box<dyn RawWatch>> {
        Err(anyhow!("silent"))
    }
    async fn lock(&self, _name: Vec<u8>, _lease: i64) -> Result<()> {
        Err(anyhow!("silent"))
    }
}

pub(super) struct PresentDnsStore;

#[async_trait::async_trait]
impl dns::Store for PresentDnsStore {
    async fn put(&self, _bucket: &str) -> Result<()> { Ok(()) }
    async fn get_value(&self, _bucket: &str) -> Result<Vec<dns::SrvRecord>> { Ok(Vec::new()) }
    async fn delete(&self, _bucket: &str) -> Result<()> { Ok(()) }
    async fn list_all(&self) -> Result<HashMap<String, Vec<dns::SrvRecord>>> { Ok(HashMap::new()) }
    async fn delete_record(&self, _record: dns::SrvRecord) -> Result<()> { Ok(()) }
    async fn close(&self) -> Result<()> { Ok(()) }
    fn string(&self) -> String { "in-memory DNS store".to_string() }
}

pub(super) fn state_with_domains() -> AppState {
    let state = AppState::new();
    *state.cells.rt.domain_names.write() = vec!["example.com".to_string()];
    let mut addresses = set::new_string_set();
    addresses.add_entry("127.0.0.1".to_string());
    *state.cells.rt.domain_i_ps.write() = addresses;
    state
}

pub(super) fn with_etcd(state: &AppState) {
    *state.cells.cfg.etcd_client.write() = Some(Arc::new(EtcdClient::with_backend(Arc::new(Silent), "")));
}
