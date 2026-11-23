//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/object-api-datatypes_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::object_api_datatypes::TransitionedObject;
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl TransitionedObject {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 5);
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "VersionID");
        output = msgp::append_string(output, &self.version_id);
        output = msgp::append_string(output, "Tier");
        output = msgp::append_string(output, &self.tier);
        output = msgp::append_string(output, "FreeVersion");
        output = msgp::append_bool(output, self.free_version);
        output = msgp::append_string(output, "Status");
        output = msgp::append_string(output, &self.status);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, TRANSITIONED_OBJECT_FIELDS)
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_version_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version_id, msgp::read_string_bytes), &["VersionID"])
    }

    fn decode_field_tier<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.tier, msgp::read_string_bytes), &["Tier"])
    }

    fn decode_field_free_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.free_version, msgp::read_bool_bytes), &["FreeVersion"])
    }

    fn decode_field_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.status, msgp::read_string_bytes), &["Status"])
    }
}

const TRANSITIONED_OBJECT_FIELDS: &[msgp::FieldDecoder<TransitionedObject>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: TransitionedObject::decode_field_name },
    msgp::FieldDecoder { name: "VersionID", bit: 0, decode: TransitionedObject::decode_field_version_id },
    msgp::FieldDecoder { name: "Tier", bit: 0, decode: TransitionedObject::decode_field_tier },
    msgp::FieldDecoder { name: "FreeVersion", bit: 0, decode: TransitionedObject::decode_field_free_version },
    msgp::FieldDecoder { name: "Status", bit: 0, decode: TransitionedObject::decode_field_status },
];
