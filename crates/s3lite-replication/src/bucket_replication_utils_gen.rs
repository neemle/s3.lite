//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-replication-utils_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use anyhow::Result;
use crate::bucket_replication_utils::{
    BucketReplicationResyncStatus, MRFReplicateEntries, MRFReplicateEntry, MRF_META_VERSION,
    ResyncTarget, ResyncTargetsInfo,
};
use s3lite_kernel::domain::kernel::arn;
use s3lite_replication_state::replication_state_slots::ReplicationStateSlots;
use s3lite_service_core::cmd::cfg;
use s3lite_service_core::cmd::hub_ports::NotificationTargets;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_msgp as msgp;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;

impl BucketReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, self.version as i64);
        output = msgp::append_string(output, "brs");
        output = msgp::append_map_of(output, self.targets_map.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| value.marshal_msg(output))?;
        output = msgp::append_string(output, "id");
        output = msgp::append_int(output, self.id as i64);
        output = msgp::append_string(output, "lu");
        output = msgp::append_go_time(output, self.last_update.clone());
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BUCKET_REPLICATION_RESYNC_STATUS_FIELDS)
    }

    fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_int_bytes), &["Version"])
    }

    fn decode_field_targets_map<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.targets_map, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["TargetsMap"])
    }

    fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_int_bytes), &["ID"])
    }

    fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_go_time_bytes), &["LastUpdate"])
    }
}

const BUCKET_REPLICATION_RESYNC_STATUS_FIELDS: &[msgp::FieldDecoder<BucketReplicationResyncStatus>] = &[
    msgp::FieldDecoder { name: "v", bit: 0, decode: BucketReplicationResyncStatus::decode_field_version },
    msgp::FieldDecoder { name: "brs", bit: 0, decode: BucketReplicationResyncStatus::decode_field_targets_map },
    msgp::FieldDecoder { name: "id", bit: 0, decode: BucketReplicationResyncStatus::decode_field_id },
    msgp::FieldDecoder { name: "lu", bit: 0, decode: BucketReplicationResyncStatus::decode_field_last_update },
];

impl MRFReplicateEntries {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "e");
        output = msgp::append_map_of(output, self.entries.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| value.marshal_msg(output))?;
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, self.version as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, MRF_REPLICATE_ENTRIES_FIELDS)
    }

    fn decode_field_entries<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.entries, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["Entries"])
    }

    fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_int_bytes), &["Version"])
    }
}

const MRF_REPLICATE_ENTRIES_FIELDS: &[msgp::FieldDecoder<MRFReplicateEntries>] = &[
    msgp::FieldDecoder { name: "e", bit: 0, decode: MRFReplicateEntries::decode_field_entries },
    msgp::FieldDecoder { name: "v", bit: 0, decode: MRFReplicateEntries::decode_field_version },
];

impl MRFReplicateEntry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "b");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "o");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "rc");
        output = msgp::append_int(output, self.retry_count as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, MRF_REPLICATE_ENTRY_FIELDS)
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    fn decode_field_retry_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.retry_count, msgp::read_int_bytes), &["RetryCount"])
    }
}

const MRF_REPLICATE_ENTRY_FIELDS: &[msgp::FieldDecoder<MRFReplicateEntry>] = &[
    msgp::FieldDecoder { name: "b", bit: 0, decode: MRFReplicateEntry::decode_field_bucket },
    msgp::FieldDecoder { name: "o", bit: 0, decode: MRFReplicateEntry::decode_field_object },
    msgp::FieldDecoder { name: "rc", bit: 0, decode: MRFReplicateEntry::decode_field_retry_count },
];

impl ResyncTarget {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 11);
        output = msgp::append_string(output, "Arn");
        output = msgp::append_string(output, &self.arn);
        output = msgp::append_string(output, "ResetID");
        output = msgp::append_string(output, &self.reset_id);
        output = msgp::append_string(output, "StartTime");
        output = msgp::append_go_time(output, self.start_time.clone());
        output = msgp::append_string(output, "EndTime");
        output = msgp::append_go_time(output, self.end_time.clone());
        output = msgp::append_string(output, "ResyncStatus");
        output = msgp::append_string(output, &self.resync_status);
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "FailedSize");
        output = msgp::append_int64(output, self.failed_size as i64);
        output = msgp::append_string(output, "FailedCount");
        output = msgp::append_int64(output, self.failed_count as i64);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Object");
        output = msgp::append_string(output, &self.object);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RESYNC_TARGET_FIELDS)
    }

    fn decode_field_arn<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.arn, msgp::read_string_bytes), &["Arn"])
    }

    fn decode_field_reset_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.reset_id, msgp::read_string_bytes), &["ResetID"])
    }

    fn decode_field_start_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_time, msgp::read_go_time_bytes), &["StartTime"])
    }

    fn decode_field_end_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.end_time, msgp::read_go_time_bytes), &["EndTime"])
    }

    fn decode_field_resync_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resync_status, msgp::read_string_bytes), &["ResyncStatus"])
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_failed_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_size, msgp::read_int64_bytes), &["FailedSize"])
    }

    fn decode_field_failed_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_count, msgp::read_int64_bytes), &["FailedCount"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }
}

const RESYNC_TARGET_FIELDS: &[msgp::FieldDecoder<ResyncTarget>] = &[
    msgp::FieldDecoder { name: "Arn", bit: 0, decode: ResyncTarget::decode_field_arn },
    msgp::FieldDecoder { name: "ResetID", bit: 0, decode: ResyncTarget::decode_field_reset_id },
    msgp::FieldDecoder { name: "StartTime", bit: 0, decode: ResyncTarget::decode_field_start_time },
    msgp::FieldDecoder { name: "EndTime", bit: 0, decode: ResyncTarget::decode_field_end_time },
    msgp::FieldDecoder { name: "ResyncStatus", bit: 0, decode: ResyncTarget::decode_field_resync_status },
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: ResyncTarget::decode_field_replicated_size },
    msgp::FieldDecoder { name: "FailedSize", bit: 0, decode: ResyncTarget::decode_field_failed_size },
    msgp::FieldDecoder { name: "FailedCount", bit: 0, decode: ResyncTarget::decode_field_failed_count },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: ResyncTarget::decode_field_replicated_count },
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: ResyncTarget::decode_field_bucket },
    msgp::FieldDecoder { name: "Object", bit: 0, decode: ResyncTarget::decode_field_object },
];

impl ResyncTargetsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "Targets");
        output = msgp::append_array_of(output, self.targets.iter(), |output, item| item.marshal_msg(output))?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, RESYNC_TARGETS_INFO_FIELDS)
    }

    fn decode_field_targets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.targets, |bytes, slot| slot.unmarshal_msg(bytes)), &["Targets"])
    }
}

const RESYNC_TARGETS_INFO_FIELDS: &[msgp::FieldDecoder<ResyncTargetsInfo>] = &[
    msgp::FieldDecoder { name: "Targets", bit: 0, decode: ResyncTargetsInfo::decode_field_targets },
];

// ===== HAND-PORTED
#[cfg(test)]
#[path = "bucket_replication_utils_gen_tests.rs"]
mod tests;
