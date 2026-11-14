//! PORT OF go-src/cmd/bootstrap-peer-server_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl ServerSystemConfig {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "NEndpoints");
        o = msgp::AppendInt(o, (*(&z.NEndpoints)) as i64);
        o = msgp::AppendString(o, "CmdLines");
        o = msgp::AppendArrayHeader(o, (&z.CmdLines).len() as u32);
        for zv1 in (&z.CmdLines).iter() {
            o = msgp::AppendString(o, zv1);
        }
        o = msgp::AppendString(o, "MinioEnv");
        o = msgp::AppendMapHeader(o, (&z.MinioEnv).len() as u32);
        for (zv2, zv3) in (&z.MinioEnv).iter() {
            o = msgp::AppendString(o, zv2);
            o = msgp::AppendString(o, zv3);
        }
        o = msgp::AppendString(o, "Checksum");
        o = msgp::AppendString(o, (&z.Checksum));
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
                "NEndpoints" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["NEndpoints"])?;
                    z.NEndpoints = v as _;
                    bts = r;
                }
                "CmdLines" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["CmdLines"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.CmdLines);
                        zv5.clear();
                        for zv6 in 0..n {
                            let mut zv4 = msgp::vec_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["CmdLines", &zv6.to_string()])?;
                            zv4 = v.into();
                            bts = r;
                            zv5.push(zv4);
                        }
                        z.CmdLines = zv5;
                    }
                }
                "MinioEnv" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["MinioEnv"])?;
                        bts = r;
                        let mut zv9 = std::mem::take(&mut z.MinioEnv);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["MinioEnv"])?;
                            zv7 = v.into();
                            bts = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["MinioEnv"])?;
                            zv8 = v.into();
                            bts = r;
                            zv9.insert(zv7, zv8);
                        }
                        z.MinioEnv = zv9;
                    }
                }
                "Checksum" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Checksum"])?;
                    z.Checksum = v.into();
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

