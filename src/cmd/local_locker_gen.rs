//! PORT OF go-src/cmd/local-locker_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

impl lockRequesterInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 9);
        o = msgp::AppendString(o, "Name");
        o = msgp::AppendString(o, (&z.Name));
        o = msgp::AppendString(o, "Writer");
        o = msgp::AppendBool(o, *(&z.Writer));
        o = msgp::AppendString(o, "UID");
        o = msgp::AppendString(o, (&z.UID));
        o = msgp::AppendString(o, "Timestamp");
        o = msgp::AppendInt64(o, (*(&z.Timestamp)) as i64);
        o = msgp::AppendString(o, "TimeLastRefresh");
        o = msgp::AppendInt64(o, (*(&z.TimeLastRefresh)) as i64);
        o = msgp::AppendString(o, "Source");
        o = msgp::AppendString(o, (&z.Source));
        o = msgp::AppendString(o, "Group");
        o = msgp::AppendBool(o, *(&z.Group));
        o = msgp::AppendString(o, "Owner");
        o = msgp::AppendString(o, (&z.Owner));
        o = msgp::AppendString(o, "Quorum");
        o = msgp::AppendInt(o, (*(&z.Quorum)) as i64);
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
                "Name" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Name"])?;
                    z.Name = v.into();
                    bts = r;
                }
                "Writer" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Writer"])?;
                    z.Writer = v;
                    bts = r;
                }
                "UID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["UID"])?;
                    z.UID = v.into();
                    bts = r;
                }
                "Timestamp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Timestamp"])?;
                    z.Timestamp = v as _;
                    bts = r;
                }
                "TimeLastRefresh" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["TimeLastRefresh"])?;
                    z.TimeLastRefresh = v as _;
                    bts = r;
                }
                "Source" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Source"])?;
                    z.Source = v.into();
                    bts = r;
                }
                "Group" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Group"])?;
                    z.Group = v;
                    bts = r;
                }
                "Owner" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Owner"])?;
                    z.Owner = v.into();
                    bts = r;
                }
                "Quorum" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Quorum"])?;
                    z.Quorum = v as _;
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

impl lockStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 6);
        o = msgp::AppendString(o, "Total");
        o = msgp::AppendInt(o, (*(&z.Total)) as i64);
        o = msgp::AppendString(o, "Writes");
        o = msgp::AppendInt(o, (*(&z.Writes)) as i64);
        o = msgp::AppendString(o, "Reads");
        o = msgp::AppendInt(o, (*(&z.Reads)) as i64);
        o = msgp::AppendString(o, "LockQueue");
        o = msgp::AppendInt(o, (*(&z.LockQueue)) as i64);
        o = msgp::AppendString(o, "LocksAbandoned");
        o = msgp::AppendInt(o, (*(&z.LocksAbandoned)) as i64);
        o = msgp::AppendString(o, "LastCleanup");
        match (&z.LastCleanup).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv1) => {
            o = msgp::AppendGoTime(o, (*zv1).clone());
            }
        }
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
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Total"])?;
                    z.Total = v as _;
                    bts = r;
                }
                "Writes" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Writes"])?;
                    z.Writes = v as _;
                    bts = r;
                }
                "Reads" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Reads"])?;
                    z.Reads = v as _;
                    bts = r;
                }
                "LockQueue" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["LockQueue"])?;
                    z.LockQueue = v as _;
                    bts = r;
                }
                "LocksAbandoned" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["LocksAbandoned"])?;
                    z.LocksAbandoned = v as _;
                    bts = r;
                }
                "LastCleanup" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.LastCleanup = None;
                    } else {
                        let mut zv2 = msgp::opt_default(&z.LastCleanup);
                        let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LastCleanup"])?;
                        zv2 = v;
                        bts = r;
                        z.LastCleanup = Some(zv2);
                    }
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

// MANUAL(msgp_gen): localLockMap: named map type map[string][]lockRequesterInfo (needs a manual codec)
