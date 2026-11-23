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
use crate::cmd::replication_types::object_retention_getter::ObjectRetentionGetter;

/// TargetClient is the struct for remote target client.
pub struct TargetClient {
    pub client: s3_client::Client,
    pub health_check_duration: Duration,
    pub bucket: String, // remote bucket target
    pub replicate_sync: bool,
    pub storage_class: String, // storage class on remote
    pub disable_proxy: bool,
    pub arn: String, // ARN to uniquely identify remote target
    pub reset_id: String,
    pub endpoint: String,
    pub secure: bool,
}

// embedded *s3c.Client
impl std::ops::Deref for TargetClient {
    type Target = s3_client::Client;
    fn deref(&self) -> &Self::Target {
        &self.client
    }
}

#[async_trait::async_trait]
impl ObjectRetentionGetter for TargetClient {
    async fn get_object_retention(&self, ctx: &Ctx, bucket_name: &str, object_name: &str, version_id: &str) -> Result<(Option<s3c::RetentionMode>, Option<Timestamp>)> {
        self.client.get_object_retention(ctx, bucket_name, object_name, version_id).await
    }
}
