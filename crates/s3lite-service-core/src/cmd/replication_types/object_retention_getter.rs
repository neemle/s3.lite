use crate::cmd::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use crate::{admin_types, s3_client};
use crate::internal::{amztime, auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use crate::internal::config::storageclass;
use crate::s3_client::pkg::{encrypt, tags};
use chrono::{DateTime, Utc};
use crate::admin_types::ProxyMetric;

/// objectRetentionGetter is the part of the replication target client used to confirm whether a
/// destination version still holds Object Lock retention.
#[async_trait::async_trait]
pub trait ObjectRetentionGetter: Send + Sync {
    async fn get_object_retention(&self, ctx: &Ctx, bucket_name: &str, object_name: &str, version_id: &str) -> Result<(Option<s3c::RetentionMode>, Option<Timestamp>)>;
}
