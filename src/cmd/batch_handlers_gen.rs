//! PORT OF go-src/cmd/batch-handlers_gen.go, go-src/cmd/batch-job-common-types_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl BatchJobPrefix {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let mut o = b;
        o = msgp::AppendArrayHeader(o, (&self.0).len() as u32);
        for zv1 in (&self.0).iter() {
            o = msgp::AppendString(o, zv1);
        }
        Ok(o)
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let mut bts = bts;
        {
            let (n, r) = msgp::Wrap(msgp::ReadArrayHeaderBytes(bts), &["BatchJobPrefix"])?;
            bts = r;
            let mut zv3 = std::mem::take(&mut self.0);
            zv3.clear();
            for zv4 in 0..n {
                let mut zv2 = msgp::vec_default(&zv3);
                let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["BatchJobPrefix", &zv4.to_string()])?;
                zv2 = v.into();
                bts = r;
                zv3.push(zv2);
            }
            self.0 = zv3;
        }
        Ok(bts)
    }
}

impl BatchJobRequest {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 7);
        o = msgp::AppendString(o, "ID");
        o = msgp::AppendString(o, (&z.ID));
        o = msgp::AppendString(o, "User");
        o = msgp::AppendString(o, (&z.User));
        o = msgp::AppendString(o, "Started");
        o = msgp::AppendGoTime(o, (*(&z.Started)).clone());
        o = msgp::AppendString(o, "Replicate");
        match (&z.Replicate).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv1) => {
            o = msgp::Wrap(zv1.MarshalMsg(o), &[])?;
            }
        }
        o = msgp::AppendString(o, "KeyRotate");
        match (&z.KeyRotate).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv2) => {
            o = msgp::Wrap(zv2.MarshalMsg(o), &[])?;
            }
        }
        o = msgp::AppendString(o, "Expire");
        match (&z.Expire).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv3) => {
            o = msgp::Wrap(zv3.MarshalMsg(o), &[])?;
            }
        }
        o = msgp::AppendString(o, "Submitter");
        match (&z.Submitter).as_ref() {
            None => { o = msgp::AppendNil(o); }
            Some(zv4) => {
            o = msgp::Wrap(zv4.MarshalMsg(o), &[])?;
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
                "ID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ID"])?;
                    z.ID = v.into();
                    bts = r;
                }
                "User" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["User"])?;
                    z.User = v.into();
                    bts = r;
                }
                "Started" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["Started"])?;
                    z.Started = v;
                    bts = r;
                }
                "Replicate" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Replicate = None;
                    } else {
                        let mut zv5 = msgp::opt_default(&z.Replicate);
                        bts = msgp::Wrap(zv5.UnmarshalMsg(bts), &["Replicate"])?;
                        z.Replicate = Some(zv5);
                    }
                }
                "KeyRotate" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.KeyRotate = None;
                    } else {
                        let mut zv6 = msgp::opt_default(&z.KeyRotate);
                        bts = msgp::Wrap(zv6.UnmarshalMsg(bts), &["KeyRotate"])?;
                        z.KeyRotate = Some(zv6);
                    }
                }
                "Expire" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Expire = None;
                    } else {
                        let mut zv7 = msgp::opt_default(&z.Expire);
                        bts = msgp::Wrap(zv7.UnmarshalMsg(bts), &["Expire"])?;
                        z.Expire = Some(zv7);
                    }
                }
                "Submitter" => {
                    if msgp::IsNil(bts) {
                        bts = msgp::ReadNilBytes(bts)?;
                        z.Submitter = None;
                    } else {
                        let mut zv8 = msgp::opt_arc_default(&z.Submitter);
                        bts = msgp::Wrap(zv8.UnmarshalMsg(bts), &["Submitter"])?;
                        z.Submitter = Some(Arc::new(zv8));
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

impl batchJobInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 21);
        o = msgp::AppendString(o, "v");
        o = msgp::AppendInt(o, (*(&z.Version)) as i64);
        o = msgp::AppendString(o, "jid");
        o = msgp::AppendString(o, (&z.JobID));
        o = msgp::AppendString(o, "jt");
        o = msgp::AppendString(o, (&z.JobType));
        o = msgp::AppendString(o, "st");
        o = msgp::AppendGoTime(o, (*(&z.StartTime)).clone());
        o = msgp::AppendString(o, "lu");
        o = msgp::AppendGoTime(o, (*(&z.LastUpdate)).clone());
        o = msgp::AppendString(o, "ra");
        o = msgp::AppendInt(o, (*(&z.RetryAttempts)) as i64);
        o = msgp::AppendString(o, "at");
        o = msgp::AppendInt(o, (*(&z.Attempts)) as i64);
        o = msgp::AppendString(o, "cmp");
        o = msgp::AppendBool(o, *(&z.Complete));
        o = msgp::AppendString(o, "fld");
        o = msgp::AppendBool(o, *(&z.Failed));
        o = msgp::AppendString(o, "lbkt");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "lobj");
        o = msgp::AppendString(o, (&z.Object));
        o = msgp::AppendString(o, "ob");
        o = msgp::AppendInt64(o, (*(&z.Objects)) as i64);
        o = msgp::AppendString(o, "dm");
        o = msgp::AppendInt64(o, (*(&z.DeleteMarkers)) as i64);
        o = msgp::AppendString(o, "obf");
        o = msgp::AppendInt64(o, (*(&z.ObjectsFailed)) as i64);
        o = msgp::AppendString(o, "dmf");
        o = msgp::AppendInt64(o, (*(&z.DeleteMarkersFailed)) as i64);
        o = msgp::AppendString(o, "bt");
        o = msgp::AppendInt64(o, (*(&z.BytesTransferred)) as i64);
        o = msgp::AppendString(o, "bf");
        o = msgp::AppendInt64(o, (*(&z.BytesFailed)) as i64);
        o = msgp::AppendString(o, "vsl");
        o = msgp::AppendInt64(o, (*(&z.VersionsSkippedLocked)) as i64);
        o = msgp::AppendString(o, "kr");
        o = msgp::AppendInt64(o, (*(&z.KeysRefused)) as i64);
        o = msgp::AppendString(o, "fr");
        o = msgp::AppendString(o, (&z.FailureReason));
        o = msgp::AppendString(o, "pr");
        o = msgp::AppendString(o, (&z.PausedReason));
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
                "jid" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["JobID"])?;
                    z.JobID = v.into();
                    bts = r;
                }
                "jt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["JobType"])?;
                    z.JobType = v.into();
                    bts = r;
                }
                "st" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["StartTime"])?;
                    z.StartTime = v;
                    bts = r;
                }
                "lu" => {
                    let (v, r) = msgp::Wrap(msgp::ReadGoTimeBytes(bts), &["LastUpdate"])?;
                    z.LastUpdate = v;
                    bts = r;
                }
                "ra" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["RetryAttempts"])?;
                    z.RetryAttempts = v as _;
                    bts = r;
                }
                "at" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Attempts"])?;
                    z.Attempts = v as _;
                    bts = r;
                }
                "cmp" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Complete"])?;
                    z.Complete = v;
                    bts = r;
                }
                "fld" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Failed"])?;
                    z.Failed = v;
                    bts = r;
                }
                "lbkt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "lobj" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Object"])?;
                    z.Object = v.into();
                    bts = r;
                }
                "ob" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["Objects"])?;
                    z.Objects = v as _;
                    bts = r;
                }
                "dm" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["DeleteMarkers"])?;
                    z.DeleteMarkers = v as _;
                    bts = r;
                }
                "obf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["ObjectsFailed"])?;
                    z.ObjectsFailed = v as _;
                    bts = r;
                }
                "dmf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["DeleteMarkersFailed"])?;
                    z.DeleteMarkersFailed = v as _;
                    bts = r;
                }
                "bt" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["BytesTransferred"])?;
                    z.BytesTransferred = v as _;
                    bts = r;
                }
                "bf" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["BytesFailed"])?;
                    z.BytesFailed = v as _;
                    bts = r;
                }
                "vsl" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["VersionsSkippedLocked"])?;
                    z.VersionsSkippedLocked = v as _;
                    bts = r;
                }
                "kr" => {
                    let (v, r) = msgp::Wrap(msgp::ReadInt64Bytes(bts), &["KeysRefused"])?;
                    z.KeysRefused = v as _;
                    bts = r;
                }
                "fr" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FailureReason"])?;
                    z.FailureReason = v.into();
                    bts = r;
                }
                "pr" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["PausedReason"])?;
                    z.PausedReason = v.into();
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

