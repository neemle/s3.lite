//! msgp codecs of the last-minute latency types (moved with the types from `cmd/storage_datatypes_gen.rs`).
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_msgp as msgp;

impl AccElem {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Total" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Total"])?;
                    z.total = v as _;
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["Size"])?;
                    z.size = v as _;
                    bts = r;
                }
                "N" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["N"])?;
                    z.n = v as _;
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

impl LastMinuteHistogram {
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::append_array_header(o, self.0.len() as u32);
        for zv1 in self.0.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        {
            let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["LastMinuteHistogram"])?;
            bts = r;
            if n as usize != self.0.len() {
                return Err(Error::new(msgp::ArrayError { wanted: self.0.len() as u32, got: n }));
            }
            for zv2 in 0..n {
                bts = msgp::wrap(self.0[zv2 as usize].unmarshal_msg(bts), &["LastMinuteHistogram", &zv2.to_string()])?;
            }
        }
        Ok(bts)
    }
}

impl LastMinuteLatency {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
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
    pub fn unmarshal_msg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::wrap(msgp::read_map_header_bytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::wrap(msgp::read_map_key_zc(bts), &[])?;
            bts = rest;
            match msgp::unsafe_string(field) {
                "Totals" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bts), &["Totals"])?;
                        bts = r;
                        if n as usize != z.totals.len() {
                            return Err(Error::new(msgp::ArrayError { wanted: z.totals.len() as u32, got: n }));
                        }
                        for zv2 in 0..n {
                            bts = msgp::wrap(z.totals[zv2 as usize].unmarshal_msg(bts), &["Totals", &zv2.to_string()])?;
                        }
                    }
                }
                "LastSec" => {
                    let (v, r) = msgp::wrap(msgp::read_int64_bytes(bts), &["LastSec"])?;
                    z.last_sec = v as _;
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
