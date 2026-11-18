//! PORT OF go-src/cmd/batch-authz_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobSubmitter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "v" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bts), &["Version"])?;
                    z.version = v as _;
                    bts = r;
                }
                "t" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["Type"])?;
                    z.type_ = v.into();
                    bts = r;
                }
                "ak" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["AccessKey"])?;
                    z.access_key = v.into();
                    bts = r;
                }
                "pu" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bts), &["ParentUser"])?;
                    z.parent_user = v.into();
                    bts = r;
                }
                "ua" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["UpdatedAt"])?;
                    z.updated_at = v;
                    bts = r;
                }
                "rb" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bts), &["RevokedBefore"])?;
                    z.revoked_before = v;
                    bts = r;
                }
                "bd" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bts), &["Binding"])?;
                    z.binding = v;
                    bts = r;
                }
                _ => {
                    bts = msgp::wrap(msgp::skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

