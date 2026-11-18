//! msgp codecs of the last-minute latency types (moved with the types from `cmd/storage_datatypes_gen.rs`).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_msgp as msgp;

impl AccElem {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 3);
        o = msgp::append_string(o, "Total");
        o = msgp::append_int64(o, (*(&z.total)) as i64);
        o = msgp::append_string(o, "Size");
        o = msgp::append_int64(o, (*(&z.size)) as i64);
        o = msgp::append_string(o, "N");
        o = msgp::append_int64(o, (*(&z.n)) as i64);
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
                "Total" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Total"])?;
                    z.total = v as _;
                    bytes = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["Size"])?;
                    z.size = v as _;
                    bytes = r;
                }
                "N" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["N"])?;
                    z.n = v as _;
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

impl LastMinuteHistogram {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_array_header(o, self.0.len() as u32);
        for zv1 in self.0.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        {
            let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["LastMinuteHistogram"])?;
            bytes = r;
            if n as usize != self.0.len() {
                return Err(Error::new(msgp::ArrayError { wanted: self.0.len() as u32, got: n }));
            }
            for zv2 in 0..n {
                bytes = msgp::wrap(self.0[zv2 as usize].unmarshal_msg(bytes), &["LastMinuteHistogram", &zv2.to_string()])?;
            }
        }
        Ok(bytes)
    }
}

impl LastMinuteLatency {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Totals");
        o = msgp::append_array_header(o, z.totals.len() as u32);
        for zv1 in z.totals.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "LastSec");
        o = msgp::append_int64(o, (*(&z.last_sec)) as i64);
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
                "Totals" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Totals"])?;
                        bytes = r;
                        if n as usize != z.totals.len() {
                            return Err(Error::new(msgp::ArrayError { wanted: z.totals.len() as u32, got: n }));
                        }
                        for zv2 in 0..n {
                            bytes = msgp::wrap(z.totals[zv2 as usize].unmarshal_msg(bytes), &["Totals", &zv2.to_string()])?;
                        }
                    }
                }
                "LastSec" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bytes), &["LastSec"])?;
                    z.last_sec = v as _;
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
