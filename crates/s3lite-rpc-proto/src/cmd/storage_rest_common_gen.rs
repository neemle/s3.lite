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
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "id");
        o = msgp::append_string(o, &z.disk_id);
        o = msgp::append_string(o, "m");
        o = msgp::append_int(o, (*(&z.scan_mode)) as i64);
        o = msgp::append_string(o, "c");
        match z.cache.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv1) => {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
            }
        }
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
                "id" => {
                    let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DiskID"])?;
                    z.disk_id = v.into();
                    bytes = r;
                }
                "m" => {
                    let (v, r) = msgp::wrap(msgp::read_int_bytes(bytes), &["ScanMode"])?;
                    z.scan_mode = v as _;
                    bytes = r;
                }
                "c" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.cache = None;
                    } else {
                        let mut zv2 = msgp::opt_box_default(&z.cache);
                        bytes = msgp::wrap(zv2.unmarshal_msg(bytes), &["Cache"])?;
                        z.cache = Some(Box::new(zv2));
                    }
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
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "u");
        match z.update.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv1) => {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
            }
        }
        o = msgp::append_string(o, "f");
        match z.final_.as_ref() {
            None => { o = msgp::append_nil(o); }
            Some(zv2) => {
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
            }
        }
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
                "u" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.update = None;
                    } else {
                        let mut zv3 = msgp::opt_box_default(&z.update);
                        bytes = msgp::wrap(zv3.unmarshal_msg(bytes), &["Update"])?;
                        z.update = Some(Box::new(zv3));
                    }
                }
                "f" => {
                    if msgp::is_nil(bytes) {
                        bytes = msgp::read_nil_bytes(bytes)?;
                        z.final_ = None;
                    } else {
                        let mut zv4 = msgp::opt_box_default(&z.final_);
                        bytes = msgp::wrap(zv4.unmarshal_msg(bytes), &["Final"])?;
                        z.final_ = Some(Box::new(zv4));
                    }
                }
                _ => {
                    bytes = msgp::wrap(msgp::skip(bytes), &[])?;
                }
            }
        }
        Ok(bytes)
    }
}

