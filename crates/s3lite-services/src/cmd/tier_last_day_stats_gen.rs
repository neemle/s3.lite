//! PORT OF go-src/cmd/tier-last-day-stats_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl DailyAllTierStats {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendMapHeader(o, (&self.0).len() as u32);
        for (zv1, zv2) in (&self.0).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        {
            let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["DailyAllTierStats"])?;
            bts = r;
            let mut zv5 = std::mem::take(&mut self.0);
            zv5.clear();
            for _ in 0..n {
                let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DailyAllTierStats"])?;
                zv3 = v.into();
                bts = r;
                let mut zv4 = msgp::ValDefault::val_default(&zv5);
                bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["DailyAllTierStats"])?;
                zv5.insert(zv3, zv4);
            }
            self.0 = zv5;
        }
        Ok(bts)
    }
}

impl lastDayTierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "Bins");
        o = msgp::AppendArrayHeader(o, (&z.Bins).len() as u32);
        for zv1 in (&z.Bins).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "UpdatedAt");
        o = msgp::AppendGoTime(o, (*(&z.UpdatedAt)).clone());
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
                "Bins" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Bins"])?;
                        bts = r;
                        if n as usize != z.Bins.len() {
                            return Err(Error::new(msgp::ArrayError { Wanted: z.Bins.len() as u32, Got: n }));
                        }
                        for zv2 in 0..n {
                            bts = msgp::Wrap(z.Bins[zv2 as usize].UnmarshalMsg(bts), &["Bins", &zv2.to_string()])?;
                        }
                    }
                }
                "UpdatedAt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["UpdatedAt"])?;
                    z.UpdatedAt = v;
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

