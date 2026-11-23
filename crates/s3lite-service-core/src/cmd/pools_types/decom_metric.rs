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

//msgp:ignore decomMetric
//go:generate stringer -type=decomMetric -trimprefix=decomMetric $GOFILE
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DecomMetric(pub u8);
