//! PORT OF go-src/cmd/background-newdisks-heal-ops_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl healingTracker {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 29);
        o = msgp::AppendString(o, "ID");
        o = msgp::AppendString(o, (&z.ID));
        o = msgp::AppendString(o, "PoolIndex");
        o = msgp::AppendInt(o, (*(&z.PoolIndex)) as i64);
        o = msgp::AppendString(o, "SetIndex");
        o = msgp::AppendInt(o, (*(&z.SetIndex)) as i64);
        o = msgp::AppendString(o, "DiskIndex");
        o = msgp::AppendInt(o, (*(&z.DiskIndex)) as i64);
        o = msgp::AppendString(o, "Path");
        o = msgp::AppendString(o, (&z.Path));
        o = msgp::AppendString(o, "Endpoint");
        o = msgp::AppendString(o, (&z.Endpoint));
        o = msgp::AppendString(o, "Started");
        o = msgp::AppendGoTime(o, (*(&z.Started)).clone());
        o = msgp::AppendString(o, "LastUpdate");
        o = msgp::AppendGoTime(o, (*(&z.LastUpdate)).clone());
        o = msgp::AppendString(o, "ObjectsTotalCount");
        o = msgp::AppendUint64(o, (*(&z.ObjectsTotalCount)) as u64);
        o = msgp::AppendString(o, "ObjectsTotalSize");
        o = msgp::AppendUint64(o, (*(&z.ObjectsTotalSize)) as u64);
        o = msgp::AppendString(o, "ItemsHealed");
        o = msgp::AppendUint64(o, (*(&z.ItemsHealed)) as u64);
        o = msgp::AppendString(o, "ItemsFailed");
        o = msgp::AppendUint64(o, (*(&z.ItemsFailed)) as u64);
        o = msgp::AppendString(o, "BytesDone");
        o = msgp::AppendUint64(o, (*(&z.BytesDone)) as u64);
        o = msgp::AppendString(o, "BytesFailed");
        o = msgp::AppendUint64(o, (*(&z.BytesFailed)) as u64);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Object");
        o = msgp::AppendString(o, (&z.Object));
        o = msgp::AppendString(o, "ResumeItemsHealed");
        o = msgp::AppendUint64(o, (*(&z.ResumeItemsHealed)) as u64);
        o = msgp::AppendString(o, "ResumeItemsFailed");
        o = msgp::AppendUint64(o, (*(&z.ResumeItemsFailed)) as u64);
        o = msgp::AppendString(o, "ResumeItemsSkipped");
        o = msgp::AppendUint64(o, (*(&z.ResumeItemsSkipped)) as u64);
        o = msgp::AppendString(o, "ResumeBytesDone");
        o = msgp::AppendUint64(o, (*(&z.ResumeBytesDone)) as u64);
        o = msgp::AppendString(o, "ResumeBytesFailed");
        o = msgp::AppendUint64(o, (*(&z.ResumeBytesFailed)) as u64);
        o = msgp::AppendString(o, "ResumeBytesSkipped");
        o = msgp::AppendUint64(o, (*(&z.ResumeBytesSkipped)) as u64);
        o = msgp::AppendString(o, "QueuedBuckets");
        o = msgp::AppendArrayHeader(o, (&z.QueuedBuckets).len() as u32);
        for zv1 in (&z.QueuedBuckets).iter() {
            o = msgp::AppendString(o, zv1);
        }
        o = msgp::AppendString(o, "HealedBuckets");
        o = msgp::AppendArrayHeader(o, (&z.HealedBuckets).len() as u32);
        for zv2 in (&z.HealedBuckets).iter() {
            o = msgp::AppendString(o, zv2);
        }
        o = msgp::AppendString(o, "HealID");
        o = msgp::AppendString(o, (&z.HealID));
        o = msgp::AppendString(o, "ItemsSkipped");
        o = msgp::AppendUint64(o, (*(&z.ItemsSkipped)) as u64);
        o = msgp::AppendString(o, "BytesSkipped");
        o = msgp::AppendUint64(o, (*(&z.BytesSkipped)) as u64);
        o = msgp::AppendString(o, "RetryAttempts");
        o = msgp::AppendUint64(o, (*(&z.RetryAttempts)) as u64);
        o = msgp::AppendString(o, "Finished");
        o = msgp::AppendBool(o, *(&z.Finished));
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
                "ID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ID"])?;
                    z.ID = v.into();
                    bts = r;
                }
                "PoolIndex" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["PoolIndex"])?;
                    z.PoolIndex = v as _;
                    bts = r;
                }
                "SetIndex" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["SetIndex"])?;
                    z.SetIndex = v as _;
                    bts = r;
                }
                "DiskIndex" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["DiskIndex"])?;
                    z.DiskIndex = v as _;
                    bts = r;
                }
                "Path" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Path"])?;
                    z.Path = v.into();
                    bts = r;
                }
                "Endpoint" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Endpoint"])?;
                    z.Endpoint = v.into();
                    bts = r;
                }
                "Started" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Started"])?;
                    z.Started = v;
                    bts = r;
                }
                "LastUpdate" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LastUpdate"])?;
                    z.LastUpdate = v;
                    bts = r;
                }
                "ObjectsTotalCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ObjectsTotalCount"])?;
                    z.ObjectsTotalCount = v as _;
                    bts = r;
                }
                "ObjectsTotalSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ObjectsTotalSize"])?;
                    z.ObjectsTotalSize = v as _;
                    bts = r;
                }
                "ItemsHealed" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ItemsHealed"])?;
                    z.ItemsHealed = v as _;
                    bts = r;
                }
                "ItemsFailed" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ItemsFailed"])?;
                    z.ItemsFailed = v as _;
                    bts = r;
                }
                "BytesDone" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["BytesDone"])?;
                    z.BytesDone = v as _;
                    bts = r;
                }
                "BytesFailed" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["BytesFailed"])?;
                    z.BytesFailed = v as _;
                    bts = r;
                }
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "Object" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Object"])?;
                    z.Object = v.into();
                    bts = r;
                }
                "ResumeItemsHealed" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ResumeItemsHealed"])?;
                    z.ResumeItemsHealed = v as _;
                    bts = r;
                }
                "ResumeItemsFailed" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ResumeItemsFailed"])?;
                    z.ResumeItemsFailed = v as _;
                    bts = r;
                }
                "ResumeItemsSkipped" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ResumeItemsSkipped"])?;
                    z.ResumeItemsSkipped = v as _;
                    bts = r;
                }
                "ResumeBytesDone" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ResumeBytesDone"])?;
                    z.ResumeBytesDone = v as _;
                    bts = r;
                }
                "ResumeBytesFailed" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ResumeBytesFailed"])?;
                    z.ResumeBytesFailed = v as _;
                    bts = r;
                }
                "ResumeBytesSkipped" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ResumeBytesSkipped"])?;
                    z.ResumeBytesSkipped = v as _;
                    bts = r;
                }
                "QueuedBuckets" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["QueuedBuckets"])?;
                        bts = r;
                        let mut zv4 = std::mem::take(&mut z.QueuedBuckets);
                        zv4.clear();
                        for zv5 in 0..n {
                            let mut zv3 = msgp::vec_default(&zv4);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["QueuedBuckets", &zv5.to_string()])?;
                            zv3 = v.into();
                            bts = r;
                            zv4.push(zv3);
                        }
                        z.QueuedBuckets = zv4;
                    }
                }
                "HealedBuckets" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["HealedBuckets"])?;
                        bts = r;
                        let mut zv7 = std::mem::take(&mut z.HealedBuckets);
                        zv7.clear();
                        for zv8 in 0..n {
                            let mut zv6 = msgp::vec_default(&zv7);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["HealedBuckets", &zv8.to_string()])?;
                            zv6 = v.into();
                            bts = r;
                            zv7.push(zv6);
                        }
                        z.HealedBuckets = zv7;
                    }
                }
                "HealID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["HealID"])?;
                    z.HealID = v.into();
                    bts = r;
                }
                "ItemsSkipped" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["ItemsSkipped"])?;
                    z.ItemsSkipped = v as _;
                    bts = r;
                }
                "BytesSkipped" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["BytesSkipped"])?;
                    z.BytesSkipped = v as _;
                    bts = r;
                }
                "RetryAttempts" => {
                    let (v, r) = msgp::Wrap(msgp::ReadUint64Bytes(bts), &["RetryAttempts"])?;
                    z.RetryAttempts = v as _;
                    bts = r;
                }
                "Finished" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Finished"])?;
                    z.Finished = v;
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

