//! msgp codecs (MarshalMsg / UnmarshalMsg), emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobKeyRotateEncryption {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "Type");
        output = self.type_.encode_msg(output);
        output = msgp::append_string(output, "Key");
        output = msgp::append_string(output, &self.key);
        output = msgp::append_string(output, "Context");
        output = msgp::append_string(output, &self.context);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_KEY_ROTATE_ENCRYPTION_FIELDS)
    }

    fn decode_field_type_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.type_.unmarshal_msg(bytes), &["Type"])
    }

    fn decode_field_key<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.key, msgp::read_string_bytes), &["Key"])
    }

    fn decode_field_context<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.context, msgp::read_string_bytes), &["Context"])
    }
}

const BATCH_JOB_KEY_ROTATE_ENCRYPTION_FIELDS: &[msgp::FieldDecoder<BatchJobKeyRotateEncryption>] = &[
    msgp::FieldDecoder { name: "Type", bit: 0, decode: BatchJobKeyRotateEncryption::decode_field_type_ },
    msgp::FieldDecoder { name: "Key", bit: 0, decode: BatchJobKeyRotateEncryption::decode_field_key },
    msgp::FieldDecoder { name: "Context", bit: 0, decode: BatchJobKeyRotateEncryption::decode_field_context },
];

impl BatchJobKeyRotateFlags {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "Filter");
        output = self.filter.encode_msg(output);
        output = msgp::append_string(output, "Notify");
        output = self.notify.encode_msg(output);
        output = msgp::append_string(output, "Retry");
        output = self.retry.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_KEY_ROTATE_FLAGS_FIELDS)
    }

    fn decode_field_filter<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.filter.unmarshal_msg(bytes), &["Filter"])
    }

    fn decode_field_notify<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.notify.unmarshal_msg(bytes), &["Notify"])
    }

    fn decode_field_retry<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.retry.unmarshal_msg(bytes), &["Retry"])
    }
}

const BATCH_JOB_KEY_ROTATE_FLAGS_FIELDS: &[msgp::FieldDecoder<BatchJobKeyRotateFlags>] = &[
    msgp::FieldDecoder { name: "Filter", bit: 0, decode: BatchJobKeyRotateFlags::decode_field_filter },
    msgp::FieldDecoder { name: "Notify", bit: 0, decode: BatchJobKeyRotateFlags::decode_field_notify },
    msgp::FieldDecoder { name: "Retry", bit: 0, decode: BatchJobKeyRotateFlags::decode_field_retry },
];

impl BatchJobKeyRotateV1 {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "APIVersion");
        output = msgp::append_string(output, &self.api_version);
        output = msgp::append_string(output, "Flags");
        output = self.flags.encode_msg(output);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Prefix");
        output = msgp::append_string(output, &self.prefix);
        output = msgp::append_string(output, "Encryption");
        output = self.encryption.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_KEY_ROTATE_V1_FIELDS)
    }

    fn decode_field_api_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.api_version, msgp::read_string_bytes), &["APIVersion"])
    }

    fn decode_field_flags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.flags.unmarshal_msg(bytes), &["Flags"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.prefix, msgp::read_string_bytes), &["Prefix"])
    }

    fn decode_field_encryption<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.encryption.unmarshal_msg(bytes), &["Encryption"])
    }
}

const BATCH_JOB_KEY_ROTATE_V1_FIELDS: &[msgp::FieldDecoder<BatchJobKeyRotateV1>] = &[
    msgp::FieldDecoder { name: "APIVersion", bit: 0, decode: BatchJobKeyRotateV1::decode_field_api_version },
    msgp::FieldDecoder { name: "Flags", bit: 0, decode: BatchJobKeyRotateV1::decode_field_flags },
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: BatchJobKeyRotateV1::decode_field_bucket },
    msgp::FieldDecoder { name: "Prefix", bit: 0, decode: BatchJobKeyRotateV1::decode_field_prefix },
    msgp::FieldDecoder { name: "Encryption", bit: 0, decode: BatchJobKeyRotateV1::decode_field_encryption },
];

impl BatchKeyRotateFilter {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 7);
        output = msgp::append_string(output, "NewerThan");
        output = msgp::append_duration(output, self.newer_than as i64);
        output = msgp::append_string(output, "OlderThan");
        output = msgp::append_duration(output, self.older_than as i64);
        output = msgp::append_string(output, "CreatedAfter");
        output = msgp::append_wire_time(output, self.created_after.clone());
        output = msgp::append_string(output, "CreatedBefore");
        output = msgp::append_wire_time(output, self.created_before.clone());
        output = msgp::append_string(output, "Tags");
        output = msgp::append_array_with(output, self.tags.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "Metadata");
        output = msgp::append_array_with(output, self.metadata.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "KMSKeyID");
        output = msgp::append_string(output, &self.kms_key_id);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_KEY_ROTATE_FILTER_FIELDS)
    }

    fn decode_field_newer_than<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.newer_than, msgp::read_duration_bytes), &["NewerThan"])
    }

    fn decode_field_older_than<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.older_than, msgp::read_duration_bytes), &["OlderThan"])
    }

    fn decode_field_created_after<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.created_after, msgp::read_wire_time_bytes), &["CreatedAfter"])
    }

    fn decode_field_created_before<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.created_before, msgp::read_wire_time_bytes), &["CreatedBefore"])
    }

    fn decode_field_tags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.tags, |bytes, slot| slot.unmarshal_msg(bytes)), &["Tags"])
    }

    fn decode_field_metadata<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.metadata, |bytes, slot| slot.unmarshal_msg(bytes)), &["Metadata"])
    }

    fn decode_field_kms_key_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.kms_key_id, msgp::read_string_bytes), &["KMSKeyID"])
    }
}

const BATCH_KEY_ROTATE_FILTER_FIELDS: &[msgp::FieldDecoder<BatchKeyRotateFilter>] = &[
    msgp::FieldDecoder { name: "NewerThan", bit: 0, decode: BatchKeyRotateFilter::decode_field_newer_than },
    msgp::FieldDecoder { name: "OlderThan", bit: 0, decode: BatchKeyRotateFilter::decode_field_older_than },
    msgp::FieldDecoder { name: "CreatedAfter", bit: 0, decode: BatchKeyRotateFilter::decode_field_created_after },
    msgp::FieldDecoder { name: "CreatedBefore", bit: 0, decode: BatchKeyRotateFilter::decode_field_created_before },
    msgp::FieldDecoder { name: "Tags", bit: 0, decode: BatchKeyRotateFilter::decode_field_tags },
    msgp::FieldDecoder { name: "Metadata", bit: 0, decode: BatchKeyRotateFilter::decode_field_metadata },
    msgp::FieldDecoder { name: "KMSKeyID", bit: 0, decode: BatchKeyRotateFilter::decode_field_kms_key_id },
];

impl BatchKeyRotateNotification {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "Endpoint");
        output = msgp::append_string(output, &self.endpoint);
        output = msgp::append_string(output, "Token");
        output = msgp::append_string(output, &self.token);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_KEY_ROTATE_NOTIFICATION_FIELDS)
    }

    fn decode_field_endpoint<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.endpoint, msgp::read_string_bytes), &["Endpoint"])
    }

    fn decode_field_token<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.token, msgp::read_string_bytes), &["Token"])
    }
}

const BATCH_KEY_ROTATE_NOTIFICATION_FIELDS: &[msgp::FieldDecoder<BatchKeyRotateNotification>] = &[
    msgp::FieldDecoder { name: "Endpoint", bit: 0, decode: BatchKeyRotateNotification::decode_field_endpoint },
    msgp::FieldDecoder { name: "Token", bit: 0, decode: BatchKeyRotateNotification::decode_field_token },
];

impl BatchKeyRotationType {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let output = bytes;
        msgp::append_string(output, &self.0)
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.0, msgp::read_string_bytes), &["BatchKeyRotationType"])
    }
}

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file) =====
#[cfg(test)]
#[path = "batch_rotate_gen_tests.rs"]
mod batch_rotate_gen_tests;
