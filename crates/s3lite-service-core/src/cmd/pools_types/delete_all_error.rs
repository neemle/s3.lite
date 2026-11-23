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

// DeleteAllError - why a purge of all versions of an object stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum DeleteAllError {
    /// DeleteAllError::DeleteAllBudget: the purge stopped at its budget, before the
    /// latest version.
    #[error("purge of all versions stopped at its budget")]
    DeleteAllBudget,
    /// DeleteAllError::DeleteAllChanged: the version a batch expiry matched is no longer
    /// the latest version of the key.
    #[error("lifecycle expiry no longer applies: the latest version changed")]
    DeleteAllChanged,
    /// DeleteAllError::DeleteAllTiered: a version of the key is in a remote tier. Removing
    /// all versions is left to a later release, which hands the remote
    /// objects to the tier cleanup.
    #[error("lifecycle expiry no longer applies: a version is transitioned")]
    DeleteAllTiered,
}
