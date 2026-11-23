//! The start-up registration of the buckets of a server in the DNS store of a federation: what is written, what is left alone,
//! what is reported as taken by another deployment and what is removed.
use anyhow::anyhow;
use async_trait::async_trait;
use crate::cmd::bucket;
use crate::cmd::bucket_federation::init_federator_backend;
use s3lite_services::cmd::{AppState, SrDepsPorts, buckets, get_hosts_slice, host};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::config::dns::{DnsError, SrvRecord, Store};
use crate::pkg::set;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
struct FakeStore {
    records: parking_lot::Mutex<HashMap<String, Vec<SrvRecord>>>,
    list_error: parking_lot::Mutex<Option<DnsError>>,
    fail_puts: bool,
    fail_list: bool,
    fail_deletes: bool,
    puts: parking_lot::Mutex<Vec<String>>,
    deletes: parking_lot::Mutex<Vec<String>>,
}

fn record(host: &str) -> SrvRecord {
    SrvRecord { host: host.to_string(), port: Some(9000.into()), ..Default::default() }
}

#[async_trait::async_trait]
impl Store for FakeStore {
    async fn put(&self, bucket: &str) -> anyhow::Result<()> {
        self.puts.lock().push(bucket.to_string());
        if self.fail_puts {
            anyhow::bail!("etcd is down");
        }
        self.records.lock().insert(bucket.to_string(), vec![record("10.0.0.1")]);
        Ok(())
    }
    async fn get_value(&self, bucket: &str) -> anyhow::Result<Vec<SrvRecord>> {
        Ok(self.records.lock().get(bucket).cloned().unwrap_or_default())
    }
    async fn delete(&self, bucket: &str) -> anyhow::Result<()> {
        self.deletes.lock().push(bucket.to_string());
        if self.fail_deletes {
            anyhow::bail!("etcd is down");
        }
        self.records.lock().remove(bucket);
        Ok(())
    }
    async fn list_all(&self) -> anyhow::Result<HashMap<String, Vec<SrvRecord>>> {
        if self.fail_list {
            anyhow::bail!("etcd is down");
        }
        match self.list_error.lock().take() {
            Some(error) => Err(error.into()),
            None => Ok(self.records.lock().clone()),
        }
    }
    async fn delete_record(&self, _: SrvRecord) -> anyhow::Result<()> {
        Ok(())
    }
    async fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn string(&self) -> String {
        "fake".to_string()
    }
}

fn node(store: FakeStore) -> (&'static AppState, Arc<FakeStore>) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let store = Arc::new(store);
    *app.cells.cfg.dns_config.write() = Some(store.clone() as Arc<dyn Store>);
    *app.cells.rt.domain_i_ps.write() = set::create_string_set(get_hosts_slice(&[record("10.0.0.1")]));
    (app, store)
}

async fn register(app: &'static AppState, buckets: &[&str]) {
    init_federator_backend(app, buckets.iter().map(|bucket| bucket.to_string()).collect()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_registers_its_new_buckets_and_removes_the_entries_of_buckets_that_are_gone() {
    let (app, store) = node(FakeStore::default());
    store.records.lock().insert("kept".to_string(), vec![record("10.0.0.1")]);
    store.records.lock().insert("taken".to_string(), vec![record("192.0.2.7")]);
    store.records.lock().insert("gone".to_string(), vec![record("10.0.0.1")]);
    store.records.lock().insert("foreign".to_string(), vec![record("192.0.2.7")]);
    register(app, &[]).await;
    assert!(store.puts.lock().is_empty() && store.deletes.lock().is_empty(), "no buckets, nothing to register");
    register(app, &["fresh", "kept", "taken"]).await;
    assert_eq!(*store.puts.lock(), ["fresh"], "an entry that is not there is written, one that matches or is held by another deployment is not");
    assert_eq!(*store.deletes.lock(), ["gone"], "the entry of a bucket that is gone is removed, the entries of others are not");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_store_without_entries_gets_all_the_buckets_and_a_store_that_fails_gets_none() {
    let (app, store) = node(FakeStore { list_error: parking_lot::Mutex::new(Some(DnsError::NoEntriesFound)), ..Default::default() });
    register(app, &["a", "b"]).await;
    let mut puts = store.puts.lock().clone();
    puts.sort();
    assert_eq!(puts, ["a", "b"]);

    let (app, store) = node(FakeStore { list_error: parking_lot::Mutex::new(Some(DnsError::NotImplemented)), ..Default::default() });
    register(app, &["a"]).await;
    assert_eq!(*store.puts.lock(), ["a"]);

    let (app, store) = node(FakeStore { fail_list: true, ..Default::default() });
    register(app, &["a", "b"]).await;
    assert!(store.puts.lock().is_empty() && store.deletes.lock().is_empty(), "a store that cannot be listed is left alone");

    let (app, store) = node(FakeStore { fail_puts: true, ..Default::default() });
    register(app, &["a", "b"]).await;
    assert!(!store.puts.lock().is_empty());
    assert!(store.records.lock().is_empty(), "a failed registration leaves nothing behind");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_domain_that_changed_rewrites_the_entries_that_match_and_a_failed_delete_is_only_logged() {
    let (app, store) = node(FakeStore { list_error: parking_lot::Mutex::new(Some(DnsError::DomainMissing)), fail_deletes: true, ..Default::default() });
    register(app, &["kept"]).await;
    assert_eq!(*store.puts.lock(), ["kept"], "without the list of the store every local bucket is written");

    let (app, store) = node(FakeStore { fail_deletes: true, ..Default::default() });
    *app.cells.rt.domain_i_ps.write() = set::create_string_set(get_hosts_slice(&[record("10.0.0.1"), record("10.0.0.2")]));
    store.records.lock().insert("kept".to_string(), vec![record("10.0.0.1")]);
    store.records.lock().insert("gone".to_string(), vec![record("10.0.0.1")]);
    register(app, &["kept"]).await;
    assert_eq!(*store.puts.lock(), ["kept"], "an entry that lacks an address of the server is written again");
    assert_eq!(*store.deletes.lock(), ["gone"]);
}
