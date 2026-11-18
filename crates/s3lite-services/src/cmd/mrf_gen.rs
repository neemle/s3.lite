//! PORT OF go-src/cmd/mrf_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl PartialOperation {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 8);
        o = msgp::append_string(o, "Bucket");
        o = msgp::append_string(o, &z.bucket);
        o = msgp::append_string(o, "Object");
        o = msgp::append_string(o, &z.object);
        o = msgp::append_string(o, "VersionID");
        o = msgp::append_string(o, &z.version_id);
        o = msgp::append_string(o, "Versions");
        o = msgp::append_bytes(o, &(&z.versions)[..]);
        o = msgp::append_string(o, "SetIndex");
        o = msgp::append_int(o, (*(&z.set_index)) as i64);
        o = msgp::append_string(o, "PoolIndex");
        o = msgp::append_int(o, (*(&z.pool_index)) as i64);
        o = msgp::append_string(o, "Queued");
        o = msgp::append_go_time(o, (*(&z.queued)).clone());
        o = msgp::append_string(o, "BitrotScan");
        o = msgp::append_bool(o, *(&z.bitrot_scan));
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
                "Bucket" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Bucket"])?;
                    z.bucket = v.into();
                    bytes = r;
                }
                "Object" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["Object"])?;
                    z.object = v.into();
                    bytes = r;
                }
                "VersionID" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["VersionID"])?;
                    z.version_id = v.into();
                    bytes = r;
                }
                "Versions" => {
                    let (v, r) = msgp::wrap(msgp::read_bytes_bytes(bytes), &["Versions"])?;
                    z.versions = v;
                    bytes = r;
                }
                "SetIndex" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["SetIndex"])?;
                    z.set_index = v as _;
                    bytes = r;
                }
                "PoolIndex" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["PoolIndex"])?;
                    z.pool_index = v as _;
                    bytes = r;
                }
                "Queued" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["Queued"])?;
                    z.queued = v;
                    bytes = r;
                }
                "BitrotScan" => {
                    let (v, r) = msgp::wrap(msgp::read_bool_bytes(bytes), &["BitrotScan"])?;
                    z.bitrot_scan = v;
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

