//! PORT OF go-src/cmd/storage-rest-common_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
//! Moved with the crate: `scripts/msgp_gen.py` walks `src/` of the root only, so do not expect it to regenerate this file.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl NsScannerOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut output = bytes;
        output = msgp::append_map_header(output, 3);
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &z.disk_id);
        output = msgp::append_string(output, "m");
        output = msgp::append_int(output, (*(&z.scan_mode)) as i64);
        output = msgp::append_string(output, "c");
        match z.cache.as_ref() {
            None => { output = msgp::append_nil(output); }
            Some(zv1) => {
            output = msgp::wrap(zv1.marshal_msg(output), &[])?;
            }
        }
        Ok(output)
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
                "id" => {
                    let (value, rest) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = value.into();
                    bytes = rest;
                }
                "m" => {
                    let (value, rest) = msgp::wrap(msgp::read_int_bytes(bytes), &["ScanMode"])?;
                    z.scan_mode = value as _;
                    bytes = rest;
                }
                "c" => {
                    bytes = msgp::read_opt_box(bytes, &mut z.cache, &["Cache"], |value, input| value.unmarshal_msg(input))?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

impl NsScannerResp {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut output = bytes;
        output = msgp::append_map_header(output, 2);
        output = msgp::append_string(output, "u");
        match z.update.as_ref() {
            None => { output = msgp::append_nil(output); }
            Some(zv1) => {
            output = msgp::wrap(zv1.marshal_msg(output), &[])?;
            }
        }
        output = msgp::append_string(output, "f");
        match z.final_.as_ref() {
            None => { output = msgp::append_nil(output); }
            Some(zv2) => {
            output = msgp::wrap(zv2.marshal_msg(output), &[])?;
            }
        }
        Ok(output)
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
                "u" => {
                    bytes = msgp::read_opt_box(bytes, &mut z.update, &["Update"], |value, input| value.unmarshal_msg(input))?;
                }
                "f" => {
                    bytes = msgp::read_opt_box(bytes, &mut z.final_, &["Final"], |value, input| value.unmarshal_msg(input))?;
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

