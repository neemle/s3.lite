//! The vocabulary of the heal context that the rest of the core and the crates below the heal crate share.
#![warn(unused_must_use)]
use super::*;
use s3lite_msgp as msgp;
use anyhow::Result;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::storage::FileSource;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::storage::StoragePath;
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::DeleteOptions;
use std::time::Duration;
use crate::cmd::DynamicSleeper;
use s3lite_ports::cmd::LocalDrives;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use anyhow::anyhow;
use crate::cmd::healing_log_event;
use crate::cmd::new_dynamic_sleeper;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::wildcard;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::Ordering;
use std::sync::LazyLock;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use s3lite_admin_types as admin_types;



/// PartialOperation is a successful upload/delete of an object
/// but not written in all disks (having quorum)
// msgp codegen (mrf_gen.go) replaced by serde derive.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PartialOperation {
    #[serde(rename = "Bucket")]
    pub bucket: String,
    #[serde(rename = "Object")]
    pub object: String,
    #[serde(rename = "VersionID")]
    pub version_id: String,
    // TODO(port): msgp `bin` encoding of []byte (needs serde_bytes)
    #[serde(rename = "Versions")]
    pub versions: Vec<u8>,
    #[serde(rename = "SetIndex")]
    pub set_index: isize,
    #[serde(rename = "PoolIndex")]
    pub pool_index: isize,
    #[serde(rename = "Queued")]
    pub queued: Timestamp,
    #[serde(rename = "BitrotScan")]
    pub bitrot_scan: bool,
}

/// What the metrics collectors read of the always present background heal sequence (the heal crate implements it over its
/// sequence; the slot stays empty while no background heal runs).
pub trait BackgroundHealView: Send + Sync {
    /// Whether the background sequence exists.
    fn is_running(&self) -> bool;
    fn last_heal_activity(&self) -> Option<Timestamp>;
    fn scanned_items(&self) -> HashMap<admin_types::HealItemType, i64>;
    fn healed_items(&self) -> HashMap<admin_types::HealItemType, i64>;
    fn failed_items(&self) -> HashMap<admin_types::HealItemType, i64>;
}

impl PartialOperation {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 8);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Object");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "VersionID");
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_string(output, "Versions");
        output = msgp::append_bytes(output, &self.versions[..]);
        output = msgp::append_string(output, "SetIndex");
        output = msgp::append_int(output, self.set_index as i64);
        output = msgp::append_string(output, "PoolIndex");
        output = msgp::append_int(output, self.pool_index as i64);
        output = msgp::append_string(output, "Queued");
        output = msgp::append_go_time(output, self.queued.clone());
        output = msgp::append_string(output, "BitrotScan");
        output = msgp::append_bool(output, self.bitrot_scan);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, PARTIAL_OPERATION_FIELDS)
    }

    pub fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    pub fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    pub fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    pub fn decode_field_versions<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versions, msgp::read_bytes_bytes), &["Versions"])
    }

    pub fn decode_field_set_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.set_index, msgp::read_int_bytes), &["SetIndex"])
    }

    pub fn decode_field_pool_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pool_index, msgp::read_int_bytes), &["PoolIndex"])
    }

    pub fn decode_field_queued<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.queued, msgp::read_go_time_bytes), &["Queued"])
    }

    pub fn decode_field_bitrot_scan<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bitrot_scan, msgp::read_bool_bytes), &["BitrotScan"])
    }
}

pub const PARTIAL_OPERATION_FIELDS: &[msgp::FieldDecoder<PartialOperation>] = &[
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: PartialOperation::decode_field_bucket },
    msgp::FieldDecoder { name: "Object", bit: 0, decode: PartialOperation::decode_field_object },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: PartialOperation::decode_field_version_id },
    msgp::FieldDecoder { name: "Versions", bit: 0, decode: PartialOperation::decode_field_versions },
    msgp::FieldDecoder { name: "SetIndex", bit: 0, decode: PartialOperation::decode_field_set_index },
    msgp::FieldDecoder { name: "PoolIndex", bit: 0, decode: PartialOperation::decode_field_pool_index },
    msgp::FieldDecoder { name: "Queued", bit: 0, decode: PartialOperation::decode_field_queued },
    msgp::FieldDecoder { name: "BitrotScan", bit: 0, decode: PartialOperation::decode_field_bitrot_scan },
];
