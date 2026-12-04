//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/erasure-server-pool-decom_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl PoolMeta {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, self.version as i64);
        output = msgp::append_string(output, "pls");
        output = msgp::append_array_with(output, self.pools.iter(), |output, item| item.encode_msg(output));
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_META_FIELDS)
    }

    fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_int_bytes), &["Version"])
    }

    fn decode_field_pools<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.pools, |bytes, slot| slot.unmarshal_msg(bytes)), &["Pools"])
    }
}

const POOL_META_FIELDS: &[msgp::FieldDecoder<PoolMeta>] = &[
    msgp::FieldDecoder { name: "v", bit: 0, decode: PoolMeta::decode_field_version },
    msgp::FieldDecoder { name: "pls", bit: 0, decode: PoolMeta::decode_field_pools },
];

impl PoolSpaceInfo {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "Free");
        output = msgp::append_int64(output, self.free as i64);
        output = msgp::append_string(output, "Total");
        output = msgp::append_int64(output, self.total as i64);
        output = msgp::append_string(output, "Used");
        output = msgp::append_int64(output, self.used as i64);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_SPACE_INFO_FIELDS)
    }

    fn decode_field_free<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.free, msgp::read_int64_bytes), &["Free"])
    }

    fn decode_field_total<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total, msgp::read_int64_bytes), &["Total"])
    }

    fn decode_field_used<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.used, msgp::read_int64_bytes), &["Used"])
    }
}

const POOL_SPACE_INFO_FIELDS: &[msgp::FieldDecoder<PoolSpaceInfo>] = &[
    msgp::FieldDecoder { name: "Free", bit: 0, decode: PoolSpaceInfo::decode_field_free },
    msgp::FieldDecoder { name: "Total", bit: 0, decode: PoolSpaceInfo::decode_field_total },
    msgp::FieldDecoder { name: "Used", bit: 0, decode: PoolSpaceInfo::decode_field_used },
];

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file) =====
#[cfg(test)]
mod erasure_server_pool_decom_gen_tests;
