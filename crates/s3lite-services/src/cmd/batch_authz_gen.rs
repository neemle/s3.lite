//! PORT OF go-src/cmd/batch-authz_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobSubmitter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 7);
        o = msgp::append_string(o, "v");
        o = msgp::append_int(o, (*(&z.version)) as i64);
        o = msgp::append_string(o, "t");
        o = msgp::append_string(o, &z.type_);
        o = msgp::append_string(o, "ak");
        o = msgp::append_string(o, &z.access_key);
        o = msgp::append_string(o, "pu");
        o = msgp::append_string(o, &z.parent_user);
        o = msgp::append_string(o, "ua");
        o = msgp::append_go_time(o, (*(&z.updated_at)).clone());
        o = msgp::append_string(o, "rb");
        o = msgp::append_go_time(o, (*(&z.revoked_before)).clone());
        o = msgp::append_string(o, "bd");
        o = msgp::append_bytes(o, &(&z.binding)[..]);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bytes) = msgp::wrap(msgp::read_map_header_bytes(bytes), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bytes), &[])?;
            bytes = rest;
            match msgp::unsafe_string(field) {
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["Version"])?;
                    z.version = v as _;
                    bytes = r;
                }
                "t" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Type"])?;
                    z.type_ = v.into();
                    bytes = r;
                }
                "ak" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["AccessKey"])?;
                    z.access_key = v.into();
                    bytes = r;
                }
                "pu" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["ParentUser"])?;
                    z.parent_user = v.into();
                    bytes = r;
                }
                "ua" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["UpdatedAt"])?;
                    z.updated_at = v;
                    bytes = r;
                }
                "rb" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["RevokedBefore"])?;
                    z.revoked_before = v;
                    bytes = r;
                }
                "bd" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Binding"])?;
                    z.binding = v;
                    bytes = r;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

