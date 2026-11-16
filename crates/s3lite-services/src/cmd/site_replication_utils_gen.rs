//! PORT OF go-src/cmd/site-replication-utils_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl SiteResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 6);
        o = msgp::AppendString(o, "v");
        o = msgp::AppendInt(o, (*(&z.Version)) as i64);
        o = msgp::AppendString(o, "ss");
        o = msgp::Wrap((&z.Status).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "did");
        o = msgp::AppendString(o, (&z.DeplID));
        o = msgp::AppendString(o, "bkts");
        o = msgp::AppendMapHeader(o, (&z.BucketStatuses).len() as u32);
        for (zv1, zv2) in (&z.BucketStatuses).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "tb");
        o = msgp::AppendInt(o, (*(&z.TotBuckets)) as i64);
        o = msgp::AppendString(o, "cst");
        o = msgp::Wrap((&z.TargetReplicationResyncStatus).MarshalMsg(o), &[])?;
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
                "ss" => {
                    bts = msgp::Wrap(z.Status.UnmarshalMsg(bts), &["Status"])?;
                }
                "did" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DeplID"])?;
                    z.DeplID = v.into();
                    bts = r;
                }
                "bkts" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["BucketStatuses"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.BucketStatuses);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["BucketStatuses"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["BucketStatuses"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.BucketStatuses = zv5;
                    }
                }
                "tb" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["TotBuckets"])?;
                    z.TotBuckets = v as _;
                    bts = r;
                }
                "cst" => {
                    bts = msgp::Wrap(z.TargetReplicationResyncStatus.UnmarshalMsg(bts), &["TargetReplicationResyncStatus"])?;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

