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
use crate::cmd::replication_types::constants::{NO_RESYNC, RESYNC_CANCELED, RESYNC_COMPLETED, RESYNC_FAILED, RESYNC_PENDING, RESYNC_STARTED};

/// ResyncStatusType status of resync operation
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ResyncStatusType(pub i32);

impl ResyncStatusType {
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        msgp::append_int(bytes, self.0 as i64)
    }

    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_int_bytes), &["ResyncStatusType"])
    }
}

impl ResyncStatusType {
    pub fn is_valid(&self) -> bool {
        *self != NO_RESYNC
    }

    pub fn string(&self) -> String {
        match *self {
            RESYNC_STARTED => "Ongoing".to_string(),
            RESYNC_COMPLETED => "Completed".to_string(),
            RESYNC_FAILED => "Failed".to_string(),
            RESYNC_PENDING => "Pending".to_string(),
            RESYNC_CANCELED => "Canceled".to_string(),
            _ => "".to_string(),
        }
    }
}

impl std::fmt::Display for ResyncStatusType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}
