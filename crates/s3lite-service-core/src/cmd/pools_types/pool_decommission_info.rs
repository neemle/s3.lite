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
use crate::cmd::pools_types::constants::POOL_DECOMMISSION_INFO_FIELDS;
use crate::cmd::pools_types::decom_bucket_info::DecomBucketInfo;

// PoolDecommissionInfo currently decommissioning information
// TODO(port): msgp keys (`msg:"st"` ...) are not representable together with the json names; json names are used.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoolDecommissionInfo {
    #[serde(rename = "startTime")]
    pub start_time: Timestamp,
    #[serde(rename = "startSize")]
    pub start_size: i64,
    #[serde(rename = "totalSize")]
    pub total_size: i64,
    #[serde(rename = "currentSize")]
    pub current_size: i64,

    #[serde(rename = "complete")]
    pub complete: bool,
    #[serde(rename = "failed")]
    pub failed: bool,
    #[serde(rename = "canceled")]
    pub canceled: bool,

    // Internal information.
    #[serde(skip)] // Go: `json:"-"`
    pub queued_buckets: Vec<String>,
    #[serde(skip)] // Go: `json:"-"`
    pub decommissioned_buckets: Vec<String>,

    // Last bucket/object decommissioned.
    #[serde(skip)] // Go: `json:"-"`
    pub bucket: String,
    // Captures prefix that is currently being
    // decommissioned inside the 'Bucket'
    #[serde(skip)] // Go: `json:"-"`
    pub prefix: String,
    #[serde(skip)] // Go: `json:"-"`
    pub object: String,

    // Verbose information
    #[serde(rename = "objectsDecommissioned")]
    pub items_decommissioned: i64,
    #[serde(rename = "objectsDecommissionedFailed")]
    pub items_decommission_failed: i64,
    #[serde(rename = "bytesDecommissioned")]
    pub bytes_done: i64,
    #[serde(rename = "bytesDecommissionedFailed")]
    pub bytes_failed: i64,
}

// Go's zero time.Time is 0001-01-01T00:00:00Z (the default Time), and it is what the admin API
// reports for the start time of a pool without a decommission.
impl Default for PoolDecommissionInfo {
    fn default() -> Self {
        PoolDecommissionInfo {
            start_time: time_zero(),
            start_size: 0,
            total_size: 0,
            current_size: 0,
            complete: false,
            failed: false,
            canceled: false,
            queued_buckets: Vec::new(),
            decommissioned_buckets: Vec::new(),
            bucket: String::new(),
            prefix: String::new(),
            object: String::new(),
            items_decommissioned: 0,
            items_decommission_failed: 0,
            bytes_done: 0,
            bytes_failed: 0,
        }
    }
}

impl PoolDecommissionInfo {
    // Clone make a copy of PoolDecommissionInfo
    // (Go tolerates a nil receiver; callers map over the Option instead)
    pub fn duplicate(&self) -> PoolDecommissionInfo {
        PoolDecommissionInfo {
            start_time: self.start_time,
            start_size: self.start_size,
            total_size: self.total_size,
            current_size: self.current_size,
            complete: self.complete,
            failed: self.failed,
            canceled: self.canceled,
            queued_buckets: self.queued_buckets.clone(),
            decommissioned_buckets: self.decommissioned_buckets.clone(),
            bucket: self.bucket.clone(),
            prefix: self.prefix.clone(),
            object: self.object.clone(),
            items_decommissioned: self.items_decommissioned,
            items_decommission_failed: self.items_decommission_failed,
            bytes_done: self.bytes_done,
            bytes_failed: self.bytes_failed,
        }
    }

    // bucketPop should be called when a bucket is done decommissioning.
    // Adds the bucket to the list of decommissioned buckets and updates resume numbers.
    pub fn bucket_pop(&mut self, bucket: &str) -> bool {
        self.decommissioned_buckets.push(bucket.to_string());
        let Some(position) = self.queued_buckets.iter().position(|queued| queued == bucket) else {
            return false;
        };
        // Bucket is done.
        self.queued_buckets.remove(position);
        // Clear tracker info.
        if self.bucket == bucket {
            self.bucket = "".to_string(); // empty this out for next bucket
            self.prefix = "".to_string(); // empty this out for the next bucket
            self.object = "".to_string(); // empty this out for next object
        }
        true
    }

    pub fn is_bucket_decommissioned(&self, bucket: &str) -> bool {
        self.decommissioned_buckets.iter().any(|decommissioned| decommissioned == bucket)
    }

    pub fn bucket_push(&mut self, bucket: &DecomBucketInfo) {
        let wanted = bucket.string();
        if self.queued_buckets.iter().any(|queued| self.is_bucket_decommissioned(queued) || *queued == wanted) {
            return;
        }
        self.queued_buckets.push(wanted);
        self.bucket = bucket.name.clone();
        self.prefix = bucket.prefix.clone();
    }
}

impl PoolDecommissionInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = msgp::append_map_header(bytes, 16);
        self.encode_fields_2(self.encode_fields_1(output))
    }

    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "st");
        output = msgp::append_wire_time(output, self.start_time.clone());
        output = msgp::append_string(output, "ss");
        output = msgp::append_int64(output, self.start_size as i64);
        output = msgp::append_string(output, "ts");
        output = msgp::append_int64(output, self.total_size as i64);
        output = msgp::append_string(output, "cs");
        output = msgp::append_int64(output, self.current_size as i64);
        output = msgp::append_string(output, "cmp");
        output = msgp::append_bool(output, self.complete);
        output = msgp::append_string(output, "fl");
        output = msgp::append_bool(output, self.failed);
        output = msgp::append_string(output, "cnl");
        output = msgp::append_bool(output, self.canceled);
        output = msgp::append_string(output, "bkts");
        output = msgp::append_array_with(output, self.queued_buckets.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "dbkts");
        output = msgp::append_array_with(output, self.decommissioned_buckets.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "bkt");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "pfx");
        output = msgp::append_string(output, &self.prefix);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "obj");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "id");
        output = msgp::append_int64(output, self.items_decommissioned as i64);
        output = msgp::append_string(output, "idf");
        output = msgp::append_int64(output, self.items_decommission_failed as i64);
        output = msgp::append_string(output, "bd");
        output = msgp::append_int64(output, self.bytes_done as i64);
        output = msgp::append_string(output, "bf");
        output = msgp::append_int64(output, self.bytes_failed as i64);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_DECOMMISSION_INFO_FIELDS)
    }

    pub(super) fn decode_field_start_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_time, msgp::read_wire_time_bytes), &["StartTime"])
    }

    pub(super) fn decode_field_start_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_size, msgp::read_int64_bytes), &["StartSize"])
    }

    pub(super) fn decode_field_total_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_size, msgp::read_int64_bytes), &["TotalSize"])
    }

    pub(super) fn decode_field_current_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.current_size, msgp::read_int64_bytes), &["CurrentSize"])
    }

    pub(super) fn decode_field_complete<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.complete, msgp::read_bool_bytes), &["Complete"])
    }

    pub(super) fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed, msgp::read_bool_bytes), &["Failed"])
    }

    pub(super) fn decode_field_canceled<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.canceled, msgp::read_bool_bytes), &["Canceled"])
    }

    pub(super) fn decode_field_queued_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.queued_buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["QueuedBuckets"])
    }

    pub(super) fn decode_field_decommissioned_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.decommissioned_buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["DecommissionedBuckets"])
    }

    pub(super) fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    pub(super) fn decode_field_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.prefix, msgp::read_string_bytes), &["Prefix"])
    }

    pub(super) fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    pub(super) fn decode_field_items_decommissioned<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.items_decommissioned, msgp::read_int64_bytes), &["ItemsDecommissioned"])
    }

    pub(super) fn decode_field_items_decommission_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.items_decommission_failed, msgp::read_int64_bytes), &["ItemsDecommissionFailed"])
    }

    pub(super) fn decode_field_bytes_done<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_done, msgp::read_int64_bytes), &["BytesDone"])
    }

    pub(super) fn decode_field_bytes_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_failed, msgp::read_int64_bytes), &["BytesFailed"])
    }
}
