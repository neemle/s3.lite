//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bootstrap-peer-server_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::bootstrap_peer_server::ServerSystemConfig;
use s3lite_types::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_msgp as msgp;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;

impl ServerSystemConfig {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "NEndpoints");
        output = msgp::append_int(output, self.n_endpoints as i64);
        output = msgp::append_string(output, "CmdLines");
        output = msgp::append_array_with(output, self.cmd_lines.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "MinioEnv");
        output = msgp::append_map_with(output, self.srv_env.iter(), |output, key| msgp::append_string(output, key), |output, value| msgp::append_string(output, value));
        output = msgp::append_string(output, "Checksum");
        output = msgp::append_string(output, &self.checksum);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SERVER_SYSTEM_CONFIG_FIELDS)
    }

    fn decode_field_n_endpoints<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.n_endpoints, msgp::read_int_bytes), &["NEndpoints"])
    }

    fn decode_field_cmd_lines<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.cmd_lines, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["CmdLines"])
    }

    fn decode_field_srv_env<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.srv_env, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["MinioEnv"])
    }

    fn decode_field_checksum<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.checksum, msgp::read_string_bytes), &["Checksum"])
    }
}

const SERVER_SYSTEM_CONFIG_FIELDS: &[msgp::FieldDecoder<ServerSystemConfig>] = &[
    msgp::FieldDecoder { name: "NEndpoints", bit: 0, decode: ServerSystemConfig::decode_field_n_endpoints },
    msgp::FieldDecoder { name: "CmdLines", bit: 0, decode: ServerSystemConfig::decode_field_cmd_lines },
    msgp::FieldDecoder { name: "MinioEnv", bit: 0, decode: ServerSystemConfig::decode_field_srv_env },
    msgp::FieldDecoder { name: "Checksum", bit: 0, decode: ServerSystemConfig::decode_field_checksum },
];
