//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/erasure-server-pool-decom_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use anyhow::Result;
use crate::erasure_server_pool_decom::PoolMeta;
use crate::pool_admin_types::PoolSpaceInfo;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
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

impl PoolMeta {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, self.version as i64);
        output = msgp::append_string(output, "pls");
        output = msgp::append_array_of(output, self.pools.iter(), |output, item| item.marshal_msg(output))?;
        Ok(output)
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
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "Free");
        output = msgp::append_int64(output, self.free as i64);
        output = msgp::append_string(output, "Total");
        output = msgp::append_int64(output, self.total as i64);
        output = msgp::append_string(output, "Used");
        output = msgp::append_int64(output, self.used as i64);
        Ok(output)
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
