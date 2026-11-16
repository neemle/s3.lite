//! PORT OF go-src/cmd/batch-authz_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl batchJobSubmitter {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "v");
        o = msgp::AppendInt(o, (*(&z.Version)) as i64);
        o = msgp::AppendString(o, "t");
        o = msgp::AppendString(o, (&z.Type));
        o = msgp::AppendString(o, "ak");
        o = msgp::AppendString(o, (&z.AccessKey));
        o = msgp::AppendString(o, "pu");
        o = msgp::AppendString(o, (&z.ParentUser));
        o = msgp::AppendString(o, "ua");
        o = msgp::AppendGoTime(o, (*(&z.UpdatedAt)).clone());
        o = msgp::AppendString(o, "rb");
        o = msgp::AppendGoTime(o, (*(&z.RevokedBefore)).clone());
        o = msgp::AppendString(o, "bd");
        o = msgp::AppendBytes(o, &(&z.Binding)[..]);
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
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Version"])?;
                    z.Version = v as _;
                    bts = r;
                }
                "t" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Type"])?;
                    z.Type = v.into();
                    bts = r;
                }
                "ak" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["AccessKey"])?;
                    z.AccessKey = v.into();
                    bts = r;
                }
                "pu" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ParentUser"])?;
                    z.ParentUser = v.into();
                    bts = r;
                }
                "ua" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["UpdatedAt"])?;
                    z.UpdatedAt = v;
                    bts = r;
                }
                "rb" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["RevokedBefore"])?;
                    z.RevokedBefore = v;
                    bts = r;
                }
                "bd" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBytesBytes(bts), &["Binding"])?;
                    z.Binding = v;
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

