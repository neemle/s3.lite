//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/batch-handlers_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobPrefix {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_array_with(output, self.0.iter(), |output, item| msgp::append_string(output, item))
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.0, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["BatchJobPrefix"])
    }
}

impl BatchJobRequest {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "ID");
        output = msgp::append_string(output, &self.id);
        output = msgp::append_string(output, "User");
        output = msgp::append_string(output, &self.user);
        output = msgp::append_string(output, "Started");
        output = msgp::append_wire_time(output, self.started.clone());
        output = msgp::append_string(output, "Replicate");
        output = msgp::append_option_with(output, self.replicate.as_ref(), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "KeyRotate");
        output = msgp::append_option_with(output, self.key_rotate.as_ref(), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "Expire");
        output = msgp::append_option_with(output, self.expire.as_ref(), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "Submitter");
        output = msgp::append_option_with(output, self.submitter.as_deref(), |output, value| value.encode_msg(output));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_REQUEST_FIELDS)
    }

    fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_string_bytes), &["ID"])
    }

    fn decode_field_user<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.user, msgp::read_string_bytes), &["User"])
    }

    fn decode_field_started<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.started, msgp::read_wire_time_bytes), &["Started"])
    }

    fn decode_field_replicate<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.replicate, |bytes, slot| slot.unmarshal_msg(bytes)), &["Replicate"])
    }

    fn decode_field_key_rotate<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.key_rotate, |bytes, slot| slot.unmarshal_msg(bytes)), &["KeyRotate"])
    }

    fn decode_field_expire<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.expire, |bytes, slot| slot.unmarshal_msg(bytes)), &["Expire"])
    }

    fn decode_field_submitter<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_shared_option_into(bytes, &mut self.submitter, |bytes, slot| slot.unmarshal_msg(bytes)), &["Submitter"])
    }
}

const BATCH_JOB_REQUEST_FIELDS: &[msgp::FieldDecoder<BatchJobRequest>] = &[
    msgp::FieldDecoder { name: "ID", bit: 0, decode: BatchJobRequest::decode_field_id },
    msgp::FieldDecoder { name: "User", bit: 0, decode: BatchJobRequest::decode_field_user },
    msgp::FieldDecoder { name: "Started", bit: 0, decode: BatchJobRequest::decode_field_started },
    msgp::FieldDecoder { name: "Replicate", bit: 0, decode: BatchJobRequest::decode_field_replicate },
    msgp::FieldDecoder { name: "KeyRotate", bit: 0, decode: BatchJobRequest::decode_field_key_rotate },
    msgp::FieldDecoder { name: "Expire", bit: 0, decode: BatchJobRequest::decode_field_expire },
    msgp::FieldDecoder { name: "Submitter", bit: 0, decode: BatchJobRequest::decode_field_submitter },
];

impl BatchJobInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 21);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, self.version as i64);
        output = msgp::append_string(output, "jid");
        output = msgp::append_string(output, &self.job_id);
        output = msgp::append_string(output, "jt");
        output = msgp::append_string(output, &self.job_type);
        output = msgp::append_string(output, "st");
        output = msgp::append_wire_time(output, self.start_time.clone());
        output = msgp::append_string(output, "lu");
        output = msgp::append_wire_time(output, self.last_update.clone());
        output = msgp::append_string(output, "ra");
        output = msgp::append_int(output, self.retry_attempts as i64);
        output = msgp::append_string(output, "at");
        output = msgp::append_int(output, self.attempts as i64);
        output = msgp::append_string(output, "cmp");
        output = msgp::append_bool(output, self.complete);
        output = msgp::append_string(output, "fld");
        output = msgp::append_bool(output, self.failed);
        output = msgp::append_string(output, "lbkt");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "lobj");
        output = msgp::append_string(output, &self.object);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "ob");
        output = msgp::append_int64(output, self.objects as i64);
        output = msgp::append_string(output, "dm");
        output = msgp::append_int64(output, self.delete_markers as i64);
        output = msgp::append_string(output, "obf");
        output = msgp::append_int64(output, self.objects_failed as i64);
        output = msgp::append_string(output, "dmf");
        output = msgp::append_int64(output, self.delete_markers_failed as i64);
        output = msgp::append_string(output, "bt");
        output = msgp::append_int64(output, self.bytes_transferred as i64);
        output = msgp::append_string(output, "bf");
        output = msgp::append_int64(output, self.bytes_failed as i64);
        output = msgp::append_string(output, "vsl");
        output = msgp::append_int64(output, self.versions_skipped_locked as i64);
        output = msgp::append_string(output, "kr");
        output = msgp::append_int64(output, self.keys_refused as i64);
        output = msgp::append_string(output, "fr");
        output = msgp::append_string(output, &self.failure_reason);
        output = msgp::append_string(output, "pr");
        output = msgp::append_string(output, &self.paused_reason);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_INFO_FIELDS)
    }

    fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_int_bytes), &["Version"])
    }

    fn decode_field_job_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.job_id, msgp::read_string_bytes), &["JobID"])
    }

    fn decode_field_job_type<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.job_type, msgp::read_string_bytes), &["JobType"])
    }

    fn decode_field_start_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_time, msgp::read_wire_time_bytes), &["StartTime"])
    }

    fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_wire_time_bytes), &["LastUpdate"])
    }

    fn decode_field_retry_attempts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.retry_attempts, msgp::read_int_bytes), &["RetryAttempts"])
    }

    fn decode_field_attempts<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.attempts, msgp::read_int_bytes), &["Attempts"])
    }

    fn decode_field_complete<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.complete, msgp::read_bool_bytes), &["Complete"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed, msgp::read_bool_bytes), &["Failed"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    fn decode_field_objects<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.objects, msgp::read_int64_bytes), &["Objects"])
    }

    fn decode_field_delete_markers<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.delete_markers, msgp::read_int64_bytes), &["DeleteMarkers"])
    }

    fn decode_field_objects_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.objects_failed, msgp::read_int64_bytes), &["ObjectsFailed"])
    }

    fn decode_field_delete_markers_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.delete_markers_failed, msgp::read_int64_bytes), &["DeleteMarkersFailed"])
    }

    fn decode_field_bytes_transferred<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_transferred, msgp::read_int64_bytes), &["BytesTransferred"])
    }

    fn decode_field_bytes_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_failed, msgp::read_int64_bytes), &["BytesFailed"])
    }

    fn decode_field_versions_skipped_locked<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.versions_skipped_locked, msgp::read_int64_bytes), &["VersionsSkippedLocked"])
    }

    fn decode_field_keys_refused<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.keys_refused, msgp::read_int64_bytes), &["KeysRefused"])
    }

    fn decode_field_failure_reason<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failure_reason, msgp::read_string_bytes), &["FailureReason"])
    }

    fn decode_field_paused_reason<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.paused_reason, msgp::read_string_bytes), &["PausedReason"])
    }
}

const BATCH_JOB_INFO_FIELDS: &[msgp::FieldDecoder<BatchJobInfo>] = &[
    msgp::FieldDecoder { name: "v", bit: 0, decode: BatchJobInfo::decode_field_version },
    msgp::FieldDecoder { name: "jid", bit: 0, decode: BatchJobInfo::decode_field_job_id },
    msgp::FieldDecoder { name: "jt", bit: 0, decode: BatchJobInfo::decode_field_job_type },
    msgp::FieldDecoder { name: "st", bit: 0, decode: BatchJobInfo::decode_field_start_time },
    msgp::FieldDecoder { name: "lu", bit: 0, decode: BatchJobInfo::decode_field_last_update },
    msgp::FieldDecoder { name: "ra", bit: 0, decode: BatchJobInfo::decode_field_retry_attempts },
    msgp::FieldDecoder { name: "at", bit: 0, decode: BatchJobInfo::decode_field_attempts },
    msgp::FieldDecoder { name: "cmp", bit: 0, decode: BatchJobInfo::decode_field_complete },
    msgp::FieldDecoder { name: "fld", bit: 0, decode: BatchJobInfo::decode_field_failed },
    msgp::FieldDecoder { name: "lbkt", bit: 0, decode: BatchJobInfo::decode_field_bucket },
    msgp::FieldDecoder { name: "lobj", bit: 0, decode: BatchJobInfo::decode_field_object },
    msgp::FieldDecoder { name: "ob", bit: 0, decode: BatchJobInfo::decode_field_objects },
    msgp::FieldDecoder { name: "dm", bit: 0, decode: BatchJobInfo::decode_field_delete_markers },
    msgp::FieldDecoder { name: "obf", bit: 0, decode: BatchJobInfo::decode_field_objects_failed },
    msgp::FieldDecoder { name: "dmf", bit: 0, decode: BatchJobInfo::decode_field_delete_markers_failed },
    msgp::FieldDecoder { name: "bt", bit: 0, decode: BatchJobInfo::decode_field_bytes_transferred },
    msgp::FieldDecoder { name: "bf", bit: 0, decode: BatchJobInfo::decode_field_bytes_failed },
    msgp::FieldDecoder { name: "vsl", bit: 0, decode: BatchJobInfo::decode_field_versions_skipped_locked },
    msgp::FieldDecoder { name: "kr", bit: 0, decode: BatchJobInfo::decode_field_keys_refused },
    msgp::FieldDecoder { name: "fr", bit: 0, decode: BatchJobInfo::decode_field_failure_reason },
    msgp::FieldDecoder { name: "pr", bit: 0, decode: BatchJobInfo::decode_field_paused_reason },
];
