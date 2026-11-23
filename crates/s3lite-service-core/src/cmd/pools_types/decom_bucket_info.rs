use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use s3lite_urlkit as url;
use s3lite_kernel::domain::kernel::bucketname::is_reserved_or_invalid_bucket;
use crate::{admin_types, s3_client};
use crate::internal::{auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;

//msgp:ignore decomBucketInfo
#[derive(Clone, Debug, Default)]
pub struct DecomBucketInfo {
    pub name: String,
    pub prefix: String,
}

impl DecomBucketInfo {
    pub fn string(&self) -> String {
        path_join(&[&self.name, &self.prefix])
    }
}

impl std::fmt::Display for DecomBucketInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}
