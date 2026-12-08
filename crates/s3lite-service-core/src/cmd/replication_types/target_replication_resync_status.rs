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
use crate::cmd::replication_types::resync_status_type::ResyncStatusType;
use crate::cmd::replication_types::constants::TARGET_REPLICATION_RESYNC_STATUS_FIELDS;

/// TargetReplicationResyncStatus status of resync of bucket for a specific target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TargetReplicationResyncStatus {
    #[serde(rename = "startTime", alias = "st")]
    pub start_time: Timestamp,
    #[serde(rename = "lastUpdated", alias = "lst")]
    pub last_update: Timestamp,
    /// Resync ID assigned to this reset
    #[serde(rename = "resyncID", alias = "id")]
    pub resync_id: String,
    /// ResyncBeforeDate - resync all objects created prior to this date
    #[serde(rename = "resyncBeforeDate", alias = "rdt")]
    pub resync_before_date: Timestamp,
    /// Status of resync operation
    #[serde(rename = "resyncStatus", alias = "rst")]
    pub resync_status: ResyncStatusType,
    /// Failed size in bytes
    #[serde(rename = "failedReplicationSize", alias = "fs")]
    pub failed_size: i64,
    /// Total number of failed operations
    #[serde(rename = "failedReplicationCount", alias = "frc")]
    pub failed_count: i64,
    /// Completed size in bytes
    #[serde(rename = "completedReplicationSize", alias = "rs")]
    pub replicated_size: i64,
    /// Total number of failed operations
    #[serde(rename = "replicationCount", alias = "rrc")]
    pub replicated_count: i64,
    /// Last bucket/object replicated.
    #[serde(skip, default)]
    pub bucket: String, // json:"-" msg:"bkt"
    #[serde(skip, default)]
    pub object: String, // json:"-" msg:"obj"
    #[serde(skip, default)]
    pub error: Option<Arc<Error>>, // json:"-" msg:"-"
}

impl TargetReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 11);
        output = msgp::append_string(output, "st");
        output = msgp::append_wire_time(output, self.start_time.clone());
        output = msgp::append_string(output, "lst");
        output = msgp::append_wire_time(output, self.last_update.clone());
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.resync_id);
        output = msgp::append_string(output, "rdt");
        output = msgp::append_wire_time(output, self.resync_before_date.clone());
        output = msgp::append_string(output, "rst");
        output = self.resync_status.encode_msg(output);
        output = msgp::append_string(output, "fs");
        output = msgp::append_int64(output, self.failed_size as i64);
        output = msgp::append_string(output, "frc");
        output = msgp::append_int64(output, self.failed_count as i64);
        output = msgp::append_string(output, "rs");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "rrc");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "bkt");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "obj");
        output = msgp::append_string(output, &self.object);
        output
    }

    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, TARGET_REPLICATION_RESYNC_STATUS_FIELDS)
    }

    pub(super) fn decode_field_start_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_time, msgp::read_wire_time_bytes), &["StartTime"])
    }

    pub(super) fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_wire_time_bytes), &["LastUpdate"])
    }

    pub(super) fn decode_field_resync_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resync_id, msgp::read_string_bytes), &["ResyncID"])
    }

    pub(super) fn decode_field_resync_before_date<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resync_before_date, msgp::read_wire_time_bytes), &["ResyncBeforeDate"])
    }

    pub(super) fn decode_field_resync_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.resync_status.unmarshal_msg(bytes), &["ResyncStatus"])
    }

    pub(super) fn decode_field_failed_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_size, msgp::read_int64_bytes), &["FailedSize"])
    }

    pub(super) fn decode_field_failed_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_count, msgp::read_int64_bytes), &["FailedCount"])
    }

    pub(super) fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    pub(super) fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    pub(super) fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    pub(super) fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }
}
