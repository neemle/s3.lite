use base64::Engine as _;
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use parking_lot::Mutex;
use s3lite_etcd::{EtcdClient, KvBackend, RawEvent, RawWatch};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Notify, broadcast};
use crate::gateway::entry::Entry;
use crate::gateway::logged::Logged;

#[derive(Default)]
pub struct State {
    pub kv: BTreeMap<Vec<u8>, Entry>,
    pub leases: BTreeMap<i64, i64>,
    pub revision: i64,
    pub next_lease: i64,
    pub log: Vec<Logged>,
    /// every call fails with this message
    pub fail: Option<String>,
    /// calls to this path fail with this message
    pub fail_path: Option<(String, String)>,
    /// the n-th call (counted from 1, in the log) to this path fails with this message
    pub fail_call: Option<(String, usize, String)>,
    /// every put waits forever
    pub stall_puts: bool,
    /// lock name -> the lease holding it
    pub locks: BTreeMap<Vec<u8>, i64>,
}
