//! msgp codecs of the last-minute latency types (moved with the types from `cmd/storage_datatypes_gen.rs`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_gostd::vendor::msgp;

impl AccElem {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Total");
        o = msgp::AppendInt64(o, (*(&z.Total)) as i64);
        o = msgp::AppendString(o, "Size");
        o = msgp::AppendInt64(o, (*(&z.Size)) as i64);
        o = msgp::AppendString(o, "N");
        o = msgp::AppendInt64(o, (*(&z.N)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Total" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Total"])?;
                    z.Total = v as _;
                    bts = r;
                }
                "Size" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Size"])?;
                    z.Size = v as _;
                    bts = r;
                }
                "N" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["N"])?;
                    z.N = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl LastMinuteHistogram {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendArrayHeader(o, (&self.0).len() as u32);
        for zv1 in (&self.0).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        {
            let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["LastMinuteHistogram"])?;
            bts = r;
            if n as usize != self.0.len() {
                return Err(Error::new(msgp::ArrayError { Wanted: self.0.len() as u32, Got: n }));
            }
            for zv2 in 0..n {
                bts = msgp::Wrap(self.0[zv2 as usize].UnmarshalMsg(bts), &["LastMinuteHistogram", &zv2.to_string()])?;
            }
        }
        Ok(bts)
    }
}

impl lastMinuteLatency {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Totals");
        o = msgp::AppendArrayHeader(o, (&z.Totals).len() as u32);
        for zv1 in (&z.Totals).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "LastSec");
        o = msgp::AppendInt64(o, (*(&z.LastSec)) as i64);
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Totals" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Totals"])?;
                        bts = r;
                        if n as usize != z.Totals.len() {
                            return Err(Error::new(msgp::ArrayError { Wanted: z.Totals.len() as u32, Got: n }));
                        }
                        for zv2 in 0..n {
                            bts = msgp::Wrap(z.Totals[zv2 as usize].UnmarshalMsg(bts), &["Totals", &zv2.to_string()])?;
                        }
                    }
                }
                "LastSec" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["LastSec"])?;
                    z.LastSec = v as _;
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}
