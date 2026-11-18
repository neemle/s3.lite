//! PORT OF go-src/cmd/tier-last-day-stats_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![warn(unused_must_use)] #![allow(unused_assignments)]
use super::*;
use crate::prelude::*;

impl DailyAllTierStats {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = bytes;
        o = msgp::append_map_header(o, self.0.len() as u32);
        for (zv1, zv2) in self.0.iter() {
            o = msgp::append_string(o, zv1);
            o = msgp::wrap(zv2.marshal_msg(o), &[])?;
        }
        Ok(o)
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let mut bytes = bytes;
        {
            let (n, r) = msgp::wrap(msgp::read_map_header_bytes(bytes), &["DailyAllTierStats"])?;
            bytes = r;
            let mut zv5 = std::mem::take(&mut self.0);
            zv5.clear();
            for _ in 0..n {
                let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                let (v, r) = msgp::wrap(msgp::read_string_bytes(bytes), &["DailyAllTierStats"])?;
                zv3 = v.into();
                bytes = r;
                let mut zv4 = msgp::ValDefault::val_default(&zv5);
                bytes = msgp::wrap(zv4.unmarshal_msg(bytes), &["DailyAllTierStats"])?;
                zv5.insert(zv3, zv4);
            }
            self.0 = zv5;
        }
        Ok(bytes)
    }
}

impl LastDayTierStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = bytes;
        o = msgp::append_map_header(o, 2);
        o = msgp::append_string(o, "Bins");
        o = msgp::append_array_header(o, z.bins.len() as u32);
        for zv1 in z.bins.iter() {
            o = msgp::wrap(zv1.marshal_msg(o), &[])?;
        }
        o = msgp::append_string(o, "UpdatedAt");
        o = msgp::append_go_time(o, (*(&z.updated_at)).clone());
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
                "Bins" => {
                    {
                        let (n, r) = msgp::wrap(msgp::read_array_header_bytes(bytes), &["Bins"])?;
                        bytes = r;
                        if n as usize != z.bins.len() {
                            return Err(Error::new(msgp::ArrayError { wanted: z.bins.len() as u32, got: n }));
                        }
                        for zv2 in 0..n {
                            bytes = msgp::wrap(z.bins[zv2 as usize].unmarshal_msg(bytes), &["Bins", &zv2.to_string()])?;
                        }
                    }
                }
                "UpdatedAt" => {
                    let (v, r) = msgp::wrap(msgp::read_go_time_bytes(bytes), &["UpdatedAt"])?;
                    z.updated_at = v;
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

