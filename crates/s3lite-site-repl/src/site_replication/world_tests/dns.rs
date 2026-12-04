//! The DNS record store of a process, as far as bucket deletion asks of it: the names put and deleted are recorded, a call
//! can be refused.
use crate::internal::config::dns::{SrvRecord, Store};
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct RecordingDns {
    /// The bucket names put, in order.
    pub(crate) puts: Mutex<Vec<String>>,
    /// The bucket names deleted, in order.
    pub(crate) deletes: Mutex<Vec<String>>,
    /// The calls (`put`, `delete`) that fail.
    refusing: Mutex<HashSet<&'static str>>,
}

impl RecordingDns {
    /// The call fails from now on.
    pub(crate) fn refuse(&self, call: &'static str) {
        self.refusing.lock().insert(call);
    }

    fn gate(&self, call: &'static str, bucket: &str) -> Result<()> {
        if self.refusing.lock().contains(call) {
            return Err(anyhow!("the DNS store refused to {call} {bucket}"));
        }
        Ok(())
    }
}

#[async_trait]
impl Store for RecordingDns {
    async fn put(&self, bucket: &str) -> Result<()> {
        self.puts.lock().push(bucket.to_string());
        self.gate("put", bucket)
    }

    async fn get_value(&self, _: &str) -> Result<Vec<SrvRecord>> {
        unreachable!("site replication reads no DNS record")
    }

    async fn delete(&self, bucket: &str) -> Result<()> {
        self.deletes.lock().push(bucket.to_string());
        self.gate("delete", bucket)
    }

    async fn list_all(&self) -> Result<HashMap<String, Vec<SrvRecord>>> {
        unreachable!("site replication lists no DNS record")
    }

    async fn delete_record(&self, _: SrvRecord) -> Result<()> {
        unreachable!("site replication deletes no single DNS record")
    }

    async fn close(&self) -> Result<()> {
        unreachable!("site replication closes no DNS store")
    }

    fn string(&self) -> String {
        "recording DNS store".into()
    }
}
