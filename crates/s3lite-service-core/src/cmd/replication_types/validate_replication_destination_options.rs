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

// validateReplicationDestinationOptions is used to configure the validation of the replication destination.
/// validateReplicationDestination uses this to configure the validation.
#[derive(Default)]
pub struct ValidateReplicationDestinationOptions {
    pub check_remote_bucket: bool,
    pub check_ready: bool,

    pub check_ready_err: dashmap::DashMap<String, Option<Arc<Error>>>, // sync.Map
}
