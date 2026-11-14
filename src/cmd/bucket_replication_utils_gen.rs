//! PORT OF go-src/cmd/bucket-replication-utils_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BucketReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 4);
        o = msgp::AppendString(o, "v");
        o = msgp::AppendInt(o, (*(&z.Version)) as i64);
        o = msgp::AppendString(o, "brs");
        o = msgp::AppendMapHeader(o, (&z.TargetsMap).len() as u32);
        for (zv1, zv2) in (&z.TargetsMap).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "id");
        o = msgp::AppendInt(o, (*(&z.ID)) as i64);
        o = msgp::AppendString(o, "lu");
        o = msgp::AppendGoTime(o, (*(&z.LastUpdate)).clone());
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
                "brs" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["TargetsMap"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.TargetsMap);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["TargetsMap"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["TargetsMap"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.TargetsMap = zv5;
                    }
                }
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ID"])?;
                    z.ID = v as _;
                    bts = r;
                }
                "lu" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LastUpdate"])?;
                    z.LastUpdate = v;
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

impl MRFReplicateEntries {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 2);
        o = msgp::AppendString(o, "e");
        o = msgp::AppendMapHeader(o, (&z.Entries).len() as u32);
        for (zv1, zv2) in (&z.Entries).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
        }
        o = msgp::AppendString(o, "v");
        o = msgp::AppendInt(o, (*(&z.Version)) as i64);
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
                "e" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Entries"])?;
                        bts = r;
                        let mut zv5 = std::mem::take(&mut z.Entries);
                        zv5.clear();
                        for _ in 0..n {
                            let mut zv3 = msgp::KeyDefault::key_default(&zv5);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Entries"])?;
                            zv3 = v.into();
                            bts = r;
                            let mut zv4 = msgp::ValDefault::val_default(&zv5);
                            bts = msgp::Wrap(zv4.UnmarshalMsg(bts), &["Entries"])?;
                            zv5.insert(zv3, zv4);
                        }
                        z.Entries = zv5;
                    }
                }
                "v" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Version"])?;
                    z.Version = v as _;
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

impl MRFReplicateEntry {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "b");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "o");
        o = msgp::AppendString(o, (&z.Object));
        o = msgp::AppendString(o, "rc");
        o = msgp::AppendInt(o, (*(&z.RetryCount)) as i64);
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
                "b" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "o" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Object"])?;
                    z.Object = v.into();
                    bts = r;
                }
                "rc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["RetryCount"])?;
                    z.RetryCount = v as _;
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

impl ReplicateDecision {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 0);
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
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ReplicationState {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 10);
        o = msgp::AppendString(o, "ReplicaTimeStamp");
        o = msgp::AppendGoTime(o, (*(&z.ReplicaTimeStamp)).clone());
        o = msgp::AppendString(o, "ReplicaStatus");
        o = msgp::AppendString(o, (&((&z.ReplicaStatus)).0));
        o = msgp::AppendString(o, "DeleteMarker");
        o = msgp::AppendBool(o, *(&z.DeleteMarker));
        o = msgp::AppendString(o, "ReplicationTimeStamp");
        o = msgp::AppendGoTime(o, (*(&z.ReplicationTimeStamp)).clone());
        o = msgp::AppendString(o, "ReplicationStatusInternal");
        o = msgp::AppendString(o, (&z.ReplicationStatusInternal));
        o = msgp::AppendString(o, "VersionPurgeStatusInternal");
        o = msgp::AppendString(o, (&z.VersionPurgeStatusInternal));
        o = msgp::AppendString(o, "ReplicateDecisionStr");
        o = msgp::AppendString(o, (&z.ReplicateDecisionStr));
        o = msgp::AppendString(o, "Targets");
        o = msgp::AppendMapHeader(o, (&z.Targets).len() as u32);
        for (zv1, zv2) in (&z.Targets).iter() {
            o = msgp::AppendString(o, zv1);
            o = msgp::AppendString(o, (&(zv2).0));
        }
        o = msgp::AppendString(o, "PurgeTargets");
        o = msgp::AppendMapHeader(o, (&z.PurgeTargets).len() as u32);
        for (zv3, zv4) in (&z.PurgeTargets).iter() {
            o = msgp::AppendString(o, zv3);
            o = msgp::AppendString(o, (&(zv4).0));
        }
        o = msgp::AppendString(o, "ResetStatusesMap");
        o = msgp::AppendMapHeader(o, (&z.ResetStatusesMap).len() as u32);
        for (zv5, zv6) in (&z.ResetStatusesMap).iter() {
            o = msgp::AppendString(o, zv5);
            o = msgp::AppendString(o, zv6);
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
                "ReplicaTimeStamp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ReplicaTimeStamp"])?;
                    z.ReplicaTimeStamp = v;
                    bts = r;
                }
                "ReplicaStatus" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicaStatus"])?;
                    z.ReplicaStatus.0 = v.into();
                    bts = r;
                }
                "DeleteMarker" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["DeleteMarker"])?;
                    z.DeleteMarker = v;
                    bts = r;
                }
                "ReplicationTimeStamp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ReplicationTimeStamp"])?;
                    z.ReplicationTimeStamp = v;
                    bts = r;
                }
                "ReplicationStatusInternal" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicationStatusInternal"])?;
                    z.ReplicationStatusInternal = v.into();
                    bts = r;
                }
                "VersionPurgeStatusInternal" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["VersionPurgeStatusInternal"])?;
                    z.VersionPurgeStatusInternal = v.into();
                    bts = r;
                }
                "ReplicateDecisionStr" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ReplicateDecisionStr"])?;
                    z.ReplicateDecisionStr = v.into();
                    bts = r;
                }
                "Targets" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["Targets"])?;
                        bts = r;
                        let mut zv9 = std::mem::take(&mut z.Targets);
                        zv9.clear();
                        for _ in 0..n {
                            let mut zv7 = msgp::KeyDefault::key_default(&zv9);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Targets"])?;
                            zv7 = v.into();
                            bts = r;
                            let mut zv8 = msgp::ValDefault::val_default(&zv9);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Targets"])?;
                            zv8.0 = v.into();
                            bts = r;
                            zv9.insert(zv7, zv8);
                        }
                        z.Targets = zv9;
                    }
                }
                "PurgeTargets" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["PurgeTargets"])?;
                        bts = r;
                        let mut zv12 = std::mem::take(&mut z.PurgeTargets);
                        zv12.clear();
                        for _ in 0..n {
                            let mut zv10 = msgp::KeyDefault::key_default(&zv12);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["PurgeTargets"])?;
                            zv10 = v.into();
                            bts = r;
                            let mut zv11 = msgp::ValDefault::val_default(&zv12);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["PurgeTargets"])?;
                            zv11.0 = v.into();
                            bts = r;
                            zv12.insert(zv10, zv11);
                        }
                        z.PurgeTargets = zv12;
                    }
                }
                "ResetStatusesMap" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &["ResetStatusesMap"])?;
                        bts = r;
                        let mut zv15 = std::mem::take(&mut z.ResetStatusesMap);
                        zv15.clear();
                        for _ in 0..n {
                            let mut zv13 = msgp::KeyDefault::key_default(&zv15);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResetStatusesMap"])?;
                            zv13 = v.into();
                            bts = r;
                            let mut zv14 = msgp::ValDefault::val_default(&zv15);
                            let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResetStatusesMap"])?;
                            zv14 = v.into();
                            bts = r;
                            zv15.insert(zv13, zv14);
                        }
                        z.ResetStatusesMap = zv15;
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

impl ResyncDecision {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 0);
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
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ResyncStatusType {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendInt(o, (*(&self.0)) as i64);
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["ResyncStatusType"])?;
        self.0 = v as _;
        bts = r;
        Ok(bts)
    }
}

impl ResyncTarget {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 11);
        o = msgp::AppendString(o, "Arn");
        o = msgp::AppendString(o, (&z.Arn));
        o = msgp::AppendString(o, "ResetID");
        o = msgp::AppendString(o, (&z.ResetID));
        o = msgp::AppendString(o, "StartTime");
        o = msgp::AppendGoTime(o, (*(&z.StartTime)).clone());
        o = msgp::AppendString(o, "EndTime");
        o = msgp::AppendGoTime(o, (*(&z.EndTime)).clone());
        o = msgp::AppendString(o, "ResyncStatus");
        o = msgp::AppendString(o, (&z.ResyncStatus));
        o = msgp::AppendString(o, "ReplicatedSize");
        o = msgp::AppendInt64(o, (*(&z.ReplicatedSize)) as i64);
        o = msgp::AppendString(o, "FailedSize");
        o = msgp::AppendInt64(o, (*(&z.FailedSize)) as i64);
        o = msgp::AppendString(o, "FailedCount");
        o = msgp::AppendInt64(o, (*(&z.FailedCount)) as i64);
        o = msgp::AppendString(o, "ReplicatedCount");
        o = msgp::AppendInt64(o, (*(&z.ReplicatedCount)) as i64);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "Object");
        o = msgp::AppendString(o, (&z.Object));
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
                "Arn" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Arn"])?;
                    z.Arn = v.into();
                    bts = r;
                }
                "ResetID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResetID"])?;
                    z.ResetID = v.into();
                    bts = r;
                }
                "StartTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["StartTime"])?;
                    z.StartTime = v;
                    bts = r;
                }
                "EndTime" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["EndTime"])?;
                    z.EndTime = v;
                    bts = r;
                }
                "ResyncStatus" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResyncStatus"])?;
                    z.ResyncStatus = v.into();
                    bts = r;
                }
                "ReplicatedSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedSize"])?;
                    z.ReplicatedSize = v as _;
                    bts = r;
                }
                "FailedSize" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["FailedSize"])?;
                    z.FailedSize = v as _;
                    bts = r;
                }
                "FailedCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["FailedCount"])?;
                    z.FailedCount = v as _;
                    bts = r;
                }
                "ReplicatedCount" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedCount"])?;
                    z.ReplicatedCount = v as _;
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
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

impl ResyncTargetDecision {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 3);
        o = msgp::AppendString(o, "Replicate");
        o = msgp::AppendBool(o, *(&z.Replicate));
        o = msgp::AppendString(o, "ResetID");
        o = msgp::AppendString(o, (&z.ResetID));
        o = msgp::AppendString(o, "ResetBeforeDate");
        o = msgp::AppendGoTime(o, (*(&z.ResetBeforeDate)).clone());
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
                "Replicate" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Replicate"])?;
                    z.Replicate = v;
                    bts = r;
                }
                "ResetID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResetID"])?;
                    z.ResetID = v.into();
                    bts = r;
                }
                "ResetBeforeDate" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ResetBeforeDate"])?;
                    z.ResetBeforeDate = v;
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

impl ResyncTargetsInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 1);
        o = msgp::AppendString(o, "Targets");
        o = msgp::AppendArrayHeader(o, (&z.Targets).len() as u32);
        for zv1 in (&z.Targets).iter() {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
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
                "Targets" => {
                    {
                        let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["Targets"])?;
                        bts = r;
                        let mut zv3 = std::mem::take(&mut z.Targets);
                        zv3.clear();
                        for zv4 in 0..n {
                            let mut zv2 = msgp::vec_default(&zv3);
                            bts = msgp::Wrap(zv2.UnmarshalMsg(bts), &["Targets", &zv4.to_string()])?;
                            zv3.push(zv2);
                        }
                        z.Targets = zv3;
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

impl TargetReplicationResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 11);
        o = msgp::AppendString(o, "st");
        o = msgp::AppendGoTime(o, (*(&z.StartTime)).clone());
        o = msgp::AppendString(o, "lst");
        o = msgp::AppendGoTime(o, (*(&z.LastUpdate)).clone());
        o = msgp::AppendString(o, "id");
        o = msgp::AppendString(o, (&z.ResyncID));
        o = msgp::AppendString(o, "rdt");
        o = msgp::AppendGoTime(o, (*(&z.ResyncBeforeDate)).clone());
        o = msgp::AppendString(o, "rst");
        o = msgp::Wrap((&z.ResyncStatus).MarshalMsg(o), &[])?;
        o = msgp::AppendString(o, "fs");
        o = msgp::AppendInt64(o, (*(&z.FailedSize)) as i64);
        o = msgp::AppendString(o, "frc");
        o = msgp::AppendInt64(o, (*(&z.FailedCount)) as i64);
        o = msgp::AppendString(o, "rs");
        o = msgp::AppendInt64(o, (*(&z.ReplicatedSize)) as i64);
        o = msgp::AppendString(o, "rrc");
        o = msgp::AppendInt64(o, (*(&z.ReplicatedCount)) as i64);
        o = msgp::AppendString(o, "bkt");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "obj");
        o = msgp::AppendString(o, (&z.Object));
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
                "st" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["StartTime"])?;
                    z.StartTime = v;
                    bts = r;
                }
                "lst" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LastUpdate"])?;
                    z.LastUpdate = v;
                    bts = r;
                }
                "id" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ResyncID"])?;
                    z.ResyncID = v.into();
                    bts = r;
                }
                "rdt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["ResyncBeforeDate"])?;
                    z.ResyncBeforeDate = v;
                    bts = r;
                }
                "rst" => {
                    bts = msgp::Wrap(z.ResyncStatus.UnmarshalMsg(bts), &["ResyncStatus"])?;
                }
                "fs" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["FailedSize"])?;
                    z.FailedSize = v as _;
                    bts = r;
                }
                "frc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["FailedCount"])?;
                    z.FailedCount = v as _;
                    bts = r;
                }
                "rs" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedSize"])?;
                    z.ReplicatedSize = v as _;
                    bts = r;
                }
                "rrc" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ReplicatedCount"])?;
                    z.ReplicatedCount = v as _;
                    bts = r;
                }
                "bkt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "obj" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Object"])?;
                    z.Object = v.into();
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

