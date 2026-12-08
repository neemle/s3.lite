//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/batch-expire_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobExpire {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "APIVersion");
        output = msgp::append_string(output, &self.api_version);
        output = msgp::append_string(output, "Bucket");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "Prefix");
        output = self.prefix.encode_msg(output);
        output = msgp::append_string(output, "NotificationCfg");
        output = self.notification_cfg.encode_msg(output);
        output = msgp::append_string(output, "Retry");
        output = self.retry.encode_msg(output);
        output = msgp::append_string(output, "Rules");
        output = msgp::append_array_with(output, self.rules.iter(), |output, item| item.encode_msg(output));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_EXPIRE_FIELDS)
    }

    fn decode_field_api_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.api_version, msgp::read_string_bytes), &["APIVersion"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.prefix.unmarshal_msg(bytes), &["Prefix"])
    }

    fn decode_field_notification_cfg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.notification_cfg.unmarshal_msg(bytes), &["NotificationCfg"])
    }

    fn decode_field_retry<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.retry.unmarshal_msg(bytes), &["Retry"])
    }

    fn decode_field_rules<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.rules, |bytes, slot| slot.unmarshal_msg(bytes)), &["Rules"])
    }
}

const BATCH_JOB_EXPIRE_FIELDS: &[msgp::FieldDecoder<BatchJobExpire>] = &[
    msgp::FieldDecoder { name: "APIVersion", bit: 0, decode: BatchJobExpire::decode_field_api_version },
    msgp::FieldDecoder { name: "Bucket", bit: 0, decode: BatchJobExpire::decode_field_bucket },
    msgp::FieldDecoder { name: "Prefix", bit: 0, decode: BatchJobExpire::decode_field_prefix },
    msgp::FieldDecoder { name: "NotificationCfg", bit: 0, decode: BatchJobExpire::decode_field_notification_cfg },
    msgp::FieldDecoder { name: "Retry", bit: 0, decode: BatchJobExpire::decode_field_retry },
    msgp::FieldDecoder { name: "Rules", bit: 0, decode: BatchJobExpire::decode_field_rules },
];

impl BatchJobExpireFilter {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 8);
        output = msgp::append_string(output, "OlderThan");
        output = msgp::append_duration(output, self.older_than.0.as_nanos() as i64);
        output = msgp::append_string(output, "CreatedBefore");
        output = msgp::append_option_with(output, self.created_before.as_ref(), |output, value| msgp::append_wire_time(output, value.clone()));
        output = msgp::append_string(output, "Tags");
        output = msgp::append_array_with(output, self.tags.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "Metadata");
        output = msgp::append_array_with(output, self.metadata.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "Size");
        output = self.size.encode_msg(output);
        output = msgp::append_string(output, "Type");
        output = msgp::append_string(output, &self.type_);
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "Purge");
        output = self.purge.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_EXPIRE_FILTER_FIELDS)
    }

    fn decode_field_older_than<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_mapped_into(bytes, &mut self.older_than, msgp::read_duration_bytes, |target, value| target.0 = std::time::Duration::from_nanos(value.max(0) as u64)), &["OlderThan"])
    }

    fn decode_field_created_before<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.created_before, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_wire_time_bytes)), &["CreatedBefore"])
    }

    fn decode_field_tags<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.tags, |bytes, slot| slot.unmarshal_msg(bytes)), &["Tags"])
    }

    fn decode_field_metadata<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.metadata, |bytes, slot| slot.unmarshal_msg(bytes)), &["Metadata"])
    }

    fn decode_field_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.size.unmarshal_msg(bytes), &["Size"])
    }

    fn decode_field_type_<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.type_, msgp::read_string_bytes), &["Type"])
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_purge<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.purge.unmarshal_msg(bytes), &["Purge"])
    }
}

const BATCH_JOB_EXPIRE_FILTER_FIELDS: &[msgp::FieldDecoder<BatchJobExpireFilter>] = &[
    msgp::FieldDecoder { name: "OlderThan", bit: 0, decode: BatchJobExpireFilter::decode_field_older_than },
    msgp::FieldDecoder { name: "CreatedBefore", bit: 0, decode: BatchJobExpireFilter::decode_field_created_before },
    msgp::FieldDecoder { name: "Tags", bit: 0, decode: BatchJobExpireFilter::decode_field_tags },
    msgp::FieldDecoder { name: "Metadata", bit: 0, decode: BatchJobExpireFilter::decode_field_metadata },
    msgp::FieldDecoder { name: "Size", bit: 0, decode: BatchJobExpireFilter::decode_field_size },
    msgp::FieldDecoder { name: "Type", bit: 0, decode: BatchJobExpireFilter::decode_field_type_ },
    msgp::FieldDecoder { name: "Name", bit: 0, decode: BatchJobExpireFilter::decode_field_name },
    msgp::FieldDecoder { name: "Purge", bit: 0, decode: BatchJobExpireFilter::decode_field_purge },
];

impl BatchJobExpirePurge {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 1);
        output = msgp::append_string(output, "RetainVersions");
        output = msgp::append_int(output, self.retain_versions as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_JOB_EXPIRE_PURGE_FIELDS)
    }

    fn decode_field_retain_versions<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.retain_versions, msgp::read_int_bytes), &["RetainVersions"])
    }
}

const BATCH_JOB_EXPIRE_PURGE_FIELDS: &[msgp::FieldDecoder<BatchJobExpirePurge>] = &[
    msgp::FieldDecoder { name: "RetainVersions", bit: 0, decode: BatchJobExpirePurge::decode_field_retain_versions },
];
