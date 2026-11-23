//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/background-newdisks-heal-ops_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::healing_tracker::HealingTracker;
use crate::ports::storage::StorageAPI;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;

impl HealingTracker {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 29);
        output = self.encode_fields_1(output)?;
        output = self.encode_fields_2(output)?;
        output = self.encode_fields_3(output)?;
        Ok(output)
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Result<Vec<u8>> {
        output = msgp::append_string(output, "ID");
        output = msgp::append_string(output, &self.id);
        output = msgp::append_string(output, "PoolIndex");
        output = msgp::append_int(output, self.pool_index as i64);
        output = msgp::append_string(output, "SetIndex");
        output = msgp::append_int(output, self.set_index as i64);
        output = msgp::append_string(output, "DiskIndex");
        output = msgp::append_int(output, self.disk_index as i64);
        output = msgp::append_string(output, "Path");
        output = msgp::append_string(output, &self.path);
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "Started");
        output = msgp::append_go_time(output, self.started.clone());
        output = msgp::append_string(output, "LastUpdate");
        output = msgp::append_go_time(output, self.last_update.clone());
        output = msgp::append_string(output, "ObjectsTotalCount");
        output = msgp::append_uint64(output, self.objects_total_count as u64);
        output = msgp::append_string(output, "ObjectsTotalSize");
        output = msgp::append_uint64(output, self.objects_total_size as u64);
        output = msgp::append_string(output, "ItemsHealed");
        output = msgp::append_uint64(output, self.items_healed as u64);
        Ok(output)
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Result<Vec<u8>> {
        output = msgp::append_string(output, "ItemsFailed");
        output = msgp::append_uint64(output, self.items_failed as u64);
        output = msgp::append_string(output, "BytesDone");
        output = msgp::append_uint64(output, self.bytes_done as u64);
        output = msgp::append_string(output, "BytesFailed");
        output = msgp::append_uint64(output, self.bytes_failed as u64);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Object");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "ResumeItemsHealed");
        output = msgp::append_uint64(output, self.resume_items_healed as u64);
        output = msgp::append_string(output, "ResumeItemsFailed");
        output = msgp::append_uint64(output, self.resume_items_failed as u64);
        output = msgp::append_string(output, "ResumeItemsSkipped");
        output = msgp::append_uint64(output, self.resume_items_skipped as u64);
        output = msgp::append_string(output, "ResumeBytesDone");
        output = msgp::append_uint64(output, self.resume_bytes_done as u64);
        output = msgp::append_string(output, "ResumeBytesFailed");
        output = msgp::append_uint64(output, self.resume_bytes_failed as u64);
        output = msgp::append_string(output, "ResumeBytesSkipped");
        output = msgp::append_uint64(output, self.resume_bytes_skipped as u64);
        Ok(output)
    }

    fn encode_fields_3(&self, mut output: Vec<u8>) -> Result<Vec<u8>> {
        output = msgp::append_string(output, "QueuedBuckets");
        output = msgp::append_array_with(output, self.queued_buckets.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "HealedBuckets");
        output = msgp::append_array_with(output, self.healed_buckets.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "HealID");
        output = msgp::append_string(output, &self.heal_id);
        output = msgp::append_string(output, "ItemsSkipped");
        output = msgp::append_uint64(output, self.items_skipped as u64);
        output = msgp::append_string(output, "BytesSkipped");
        output = msgp::append_uint64(output, self.bytes_skipped as u64);
        output = msgp::append_string(output, "RetryAttempts");
        output = msgp::append_uint64(output, self.retry_attempts as u64);
        output = msgp::append_string(output, "Finished");
        output = msgp::append_bool(output, self.finished);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, HEALING_TRACKER_FIELDS)
    }

    fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_string_bytes), &["ID"])
    }

    fn decode_field_pool_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pool_index, msgp::read_int_bytes), &["PoolIndex"])
    }

    fn decode_field_set_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.set_index, msgp::read_int_bytes), &["SetIndex"])
    }

    fn decode_field_disk_index<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.disk_index, msgp::read_int_bytes), &["DiskIndex"])
    }

    fn decode_field_path<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.path, msgp::read_string_bytes), &["Path"])
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_started<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.started, msgp::read_go_time_bytes), &["Started"])
    }

    fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_go_time_bytes), &["LastUpdate"])
    }

    fn decode_field_objects_total_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.objects_total_count, msgp::read_uint64_bytes), &["ObjectsTotalCount"])
    }

    fn decode_field_objects_total_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.objects_total_size, msgp::read_uint64_bytes), &["ObjectsTotalSize"])
    }

    fn decode_field_items_healed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.items_healed, msgp::read_uint64_bytes), &["ItemsHealed"])
    }

    fn decode_field_items_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.items_failed, msgp::read_uint64_bytes), &["ItemsFailed"])
    }

    fn decode_field_bytes_done<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_done, msgp::read_uint64_bytes), &["BytesDone"])
    }

    fn decode_field_bytes_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_failed, msgp::read_uint64_bytes), &["BytesFailed"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    fn decode_field_resume_items_healed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resume_items_healed, msgp::read_uint64_bytes), &["ResumeItemsHealed"])
    }

    fn decode_field_resume_items_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resume_items_failed, msgp::read_uint64_bytes), &["ResumeItemsFailed"])
    }

    fn decode_field_resume_items_skipped<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resume_items_skipped, msgp::read_uint64_bytes), &["ResumeItemsSkipped"])
    }

    fn decode_field_resume_bytes_done<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resume_bytes_done, msgp::read_uint64_bytes), &["ResumeBytesDone"])
    }

    fn decode_field_resume_bytes_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resume_bytes_failed, msgp::read_uint64_bytes), &["ResumeBytesFailed"])
    }

    fn decode_field_resume_bytes_skipped<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.resume_bytes_skipped, msgp::read_uint64_bytes), &["ResumeBytesSkipped"])
    }

    fn decode_field_queued_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.queued_buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["QueuedBuckets"])
    }

    fn decode_field_healed_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.healed_buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["HealedBuckets"])
    }

    fn decode_field_heal_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.heal_id, msgp::read_string_bytes), &["HealID"])
    }

    fn decode_field_items_skipped<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.items_skipped, msgp::read_uint64_bytes), &["ItemsSkipped"])
    }

    fn decode_field_bytes_skipped<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_skipped, msgp::read_uint64_bytes), &["BytesSkipped"])
    }

    fn decode_field_retry_attempts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.retry_attempts, msgp::read_uint64_bytes), &["RetryAttempts"])
    }

    fn decode_field_finished<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.finished, msgp::read_bool_bytes), &["Finished"])
    }
}

const HEALING_TRACKER_FIELDS: &[msgp::FieldDecoder<HealingTracker>] = &[
    msgp::FieldDecoder { name: "ID", bit: 0, decode: HealingTracker::decode_field_id },
    msgp::FieldDecoder { name: "PoolIndex", bit: 0, decode: HealingTracker::decode_field_pool_index },
    msgp::FieldDecoder { name: "SetIndex", bit: 0, decode: HealingTracker::decode_field_set_index },
    msgp::FieldDecoder { name: "DiskIndex", bit: 0, decode: HealingTracker::decode_field_disk_index },
    msgp::FieldDecoder { name: "Path", bit: 0, decode: HealingTracker::decode_field_path },
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: HealingTracker::decode_field_endpoint },
    msgp::FieldDecoder { name: "Started", bit: 0, decode: HealingTracker::decode_field_started },
    msgp::FieldDecoder { name: "LastUpdate", bit: 0, decode: HealingTracker::decode_field_last_update },
    msgp::FieldDecoder { name: "ObjectsTotalCount", bit: 0, decode: HealingTracker::decode_field_objects_total_count },
    msgp::FieldDecoder { name: "ObjectsTotalSize", bit: 0, decode: HealingTracker::decode_field_objects_total_size },
    msgp::FieldDecoder { name: "ItemsHealed", bit: 0, decode: HealingTracker::decode_field_items_healed },
    msgp::FieldDecoder { name: "ItemsFailed", bit: 0, decode: HealingTracker::decode_field_items_failed },
    msgp::FieldDecoder { name: "BytesDone", bit: 0, decode: HealingTracker::decode_field_bytes_done },
    msgp::FieldDecoder { name: "BytesFailed", bit: 0, decode: HealingTracker::decode_field_bytes_failed },
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: HealingTracker::decode_field_bucket },
    msgp::FieldDecoder { name: "Object", bit: 0, decode: HealingTracker::decode_field_object },
    msgp::FieldDecoder { name: "ResumeItemsHealed", bit: 0, decode: HealingTracker::decode_field_resume_items_healed },
    msgp::FieldDecoder { name: "ResumeItemsFailed", bit: 0, decode: HealingTracker::decode_field_resume_items_failed },
    msgp::FieldDecoder { name: "ResumeItemsSkipped", bit: 0, decode: HealingTracker::decode_field_resume_items_skipped },
    msgp::FieldDecoder { name: "ResumeBytesDone", bit: 0, decode: HealingTracker::decode_field_resume_bytes_done },
    msgp::FieldDecoder { name: "ResumeBytesFailed", bit: 0, decode: HealingTracker::decode_field_resume_bytes_failed },
    msgp::FieldDecoder { name: "ResumeBytesSkipped", bit: 0, decode: HealingTracker::decode_field_resume_bytes_skipped },
    msgp::FieldDecoder { name: "QueuedBuckets", bit: 0, decode: HealingTracker::decode_field_queued_buckets },
    msgp::FieldDecoder { name: "HealedBuckets", bit: 0, decode: HealingTracker::decode_field_healed_buckets },
    msgp::FieldDecoder { name: "HealID", bit: 0, decode: HealingTracker::decode_field_heal_id },
    msgp::FieldDecoder { name: "ItemsSkipped", bit: 0, decode: HealingTracker::decode_field_items_skipped },
    msgp::FieldDecoder { name: "BytesSkipped", bit: 0, decode: HealingTracker::decode_field_bytes_skipped },
    msgp::FieldDecoder { name: "RetryAttempts", bit: 0, decode: HealingTracker::decode_field_retry_attempts },
    msgp::FieldDecoder { name: "Finished", bit: 0, decode: HealingTracker::decode_field_finished },
];
