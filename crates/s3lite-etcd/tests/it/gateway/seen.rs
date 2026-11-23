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

/// One request seen by the operator webhook: method, request target, `Authorization` header.
pub type Seen = (String, String, Option<String>);
