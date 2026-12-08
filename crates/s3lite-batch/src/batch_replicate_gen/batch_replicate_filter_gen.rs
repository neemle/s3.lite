//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/batch-replicate_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::batch_replicate::BatchReplicateFilter;
use crate::msgp;
use crate::prelude::Result;

impl BatchReplicateFilter {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "NewerThan");
        output = msgp::append_duration(output, self.newer_than.0.as_nanos() as i64);
        output = msgp::append_string(output, "OlderThan");
        output = msgp::append_duration(output, self.older_than.0.as_nanos() as i64);
        output = msgp::append_string(output, "CreatedAfter");
        output = msgp::append_wire_time(output, self.created_after.clone());
        output = msgp::append_string(output, "CreatedBefore");
        output = msgp::append_wire_time(output, self.created_before.clone());
        output = msgp::append_string(output, "Tags");
        output = msgp::append_array_with(output, self.tags.iter(), |output, item| item.encode_msg(output));
        output = msgp::append_string(output, "Metadata");
        output = msgp::append_array_with(output, self.metadata.iter(), |output, item| item.encode_msg(output));
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BATCH_REPLICATE_FILTER_FIELDS)
    }

    fn decode_field_newer_than<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_mapped_into(bytes, &mut self.newer_than, msgp::read_duration_bytes, |target, value| target.0 = std::time::Duration::from_nanos(value.max(0) as u64)), &["NewerThan"])
    }

    fn decode_field_older_than<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_mapped_into(bytes, &mut self.older_than, msgp::read_duration_bytes, |target, value| target.0 = std::time::Duration::from_nanos(value.max(0) as u64)), &["OlderThan"])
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
}

const BATCH_REPLICATE_FILTER_FIELDS: &[msgp::FieldDecoder<BatchReplicateFilter>] = &[
    msgp::FieldDecoder { name: "NewerThan", bit: 0, decode: BatchReplicateFilter::decode_field_newer_than },
    msgp::FieldDecoder { name: "OlderThan", bit: 0, decode: BatchReplicateFilter::decode_field_older_than },
    msgp::FieldDecoder { name: "CreatedAfter", bit: 0, decode: BatchReplicateFilter::decode_field_created_after },
    msgp::FieldDecoder { name: "CreatedBefore", bit: 0, decode: BatchReplicateFilter::decode_field_created_before },
    msgp::FieldDecoder { name: "Tags", bit: 0, decode: BatchReplicateFilter::decode_field_tags },
    msgp::FieldDecoder { name: "Metadata", bit: 0, decode: BatchReplicateFilter::decode_field_metadata },
];
