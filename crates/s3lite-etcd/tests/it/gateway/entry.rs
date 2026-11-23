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

#[derive(Clone, Debug)]
pub struct Entry {
    pub value: Vec<u8>,
    pub lease: i64,
    pub mod_revision: i64,
}
