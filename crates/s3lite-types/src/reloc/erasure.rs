//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as RawURLEncoding;
use base64::Engine as _;
use chrono::{TimeZone, Utc};
use once_cell::sync::Lazy;
use s3lite_gostd::vendor::msgp;
use s3lite_madmin as madmin;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const tierFVID: &str = "tier-free-versionID";
pub const tierFVMarker: &str = "tier-free-marker";
pub const tierSkipFVID: &str = "tier-skip-fvid";

pub const erasureAlgorithm: &str = "rs-vandermonde";

pub static timeSentinel1970: Lazy<s3lite_kernel::domain::kernel::gotime::Time> = Lazy::new(|| s3lite_kernel::domain::kernel::gotime::Time::from_unix(0, 1).unwrap_or_default()); // 1970 used for special cases when xlmeta.version == 0

pub static errDataMovementSuperseded: s3lite_gostd::vendor::errors::SentinelErr = s3lite_gostd::vendor::errors::SentinelErr::new("another pool holds a newer copy");

// hashOrder - hashes input key to return consistent
// hashed integer slice. Returned integer order is salted
// with an input key. This results in consistent order.
// NOTE: collisions are fine, we are not looking for uniqueness
// in the slices returned.
pub fn hashOrder(key: &str, cardinality: i64) -> Vec<usize> {
    if cardinality <= 0 {
        // Returns an empty int slice for cardinality < 0.
        return Vec::new();
    }

    let cardinality = cardinality as usize;
    let mut nums: Vec<usize> = vec![0; cardinality];
    let keyCrc = crc32fast::hash(key.as_bytes()); // crc32.Checksum(.., crc32.IEEETable)

    let start = (keyCrc % (cardinality as u32)) as usize;
    for i in 1..=cardinality {
        nums[i - 1] = 1 + ((start + i) % cardinality);
    }
    nums
}

// objectLockRequest is one object lock that lockObjects takes.
#[derive(Clone, Default)]
pub struct objectLockRequest {
    pub bucket: String,
    pub object: String,
    pub write: bool,
}


// HealthOptions takes input options to return specific information
#[derive(Clone, Debug, Default)]
pub struct HealthOptions {
    pub Maintenance: bool,
    pub DeploymentType: String,
    pub NoLogging: bool,
}

// anonymous struct element type of HealthResult.ESHealth
#[derive(Clone, Debug, Default)]
pub struct HealthResult_ESHealth {
    pub Maintenance: bool,
    pub PoolID: i32,
    pub SetID: i32,
    pub Healthy: bool,
    pub HealthyRead: bool,
    pub HealthyDrives: i32,
    pub HealingDrives: i32,
    pub ReadQuorum: i32,
    pub WriteQuorum: i32,
}

// HealthResult returns the current state of the system, also
// additionally with any specific heuristic information which
// was queried
#[derive(Clone, Debug, Default)]
pub struct HealthResult {
    pub Healthy: bool,
    pub HealthyRead: bool,
    pub HealingDrives: i32,
    pub ESHealth: Vec<HealthResult_ESHealth>,
    pub WriteQuorum: i32,
    pub ReadQuorum: i32,
    pub UsingDefaults: bool,
}

impl HealthResult {
    pub fn String(&self) -> String {
        let mut str = String::new();
        for (i, es) in self.ESHealth.iter().enumerate() {
            str.push_str("(Pool: ");
            str.push_str(&es.PoolID.to_string());
            str.push_str(" Set: ");
            str.push_str(&es.SetID.to_string());
            str.push_str(" Healthy: ");
            str.push_str(&es.Healthy.to_string());
            if i == 0 {
                str.push_str(")");
            } else {
                str.push_str(") | ");
            }
        }
        str
    }
}

// HealObjectFn closure function heals the object.
pub type HealObjectFn = Arc<dyn Fn(String, String, String, madmin::HealScanMode) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;

// copyObjectPlan fixes placement before a caller prepares encrypted or compressed
// bytes. A reference can only be made in the pool holding the source version.
#[derive(Clone, Debug, Default)]
pub struct copyObjectPlan {
    pub poolIdx: i32,
    pub rewrite: bool,
}

// multipartUploadTime is shared by stored records and continuation markers.
// The time is part of the immutable upload ID, so a removed marker still
// identifies the same ordering boundary.
pub fn multipartUploadTime(uploadUUID: &str) -> Option<s3lite_kernel::domain::kernel::gotime::Time> {
    if uploadUUID.len() < 38 || uploadUUID.as_bytes()[36] != b'x' {
        return None;
    }
    if !uploadUUID.is_char_boundary(36) || !uploadUUID.is_char_boundary(37) {
        return None;
    }
    if uuid::Uuid::parse_str(&uploadUUID[..36]).is_err() {
        return None;
    }
    let ns = match uploadUUID[37..].parse::<i64>() {
        Ok(ns) => ns,
        Err(_) => return None,
    };
    if ns <= 0 || ns.to_string() != uploadUUID[37..] {
        return None;
    }
    Some(s3lite_kernel::domain::kernel::gotime::Time(Utc.timestamp_nanos(ns)))
}

pub fn multipartMarkerTime(uploadID: &str) -> Option<s3lite_kernel::domain::kernel::gotime::Time> {
    let b = match RawURLEncoding.decode(uploadID) {
        Ok(b) => b,
        Err(_) => return None,
    };
    let s = String::from_utf8_lossy(&b).to_string();
    let (_, uploadUUID) = s.split_once('.')?;
    multipartUploadTime(uploadUUID)
}

// WalkDirOptions provides options for WalkDir operations.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WalkDirOptions {
    // Bucket to scanner
    pub Bucket: String,

    // Directory inside the bucket.
    pub BaseDir: String,

    // Do a full recursive scan.
    pub Recursive: bool,

    // ReportNotFound will return errFileNotFound if all disks reports the BaseDir cannot be found.
    pub ReportNotFound: bool,

    // FilterPrefix will only return results with given prefix within folder.
    // Should never contain a slash.
    pub FilterPrefix: String,

    // ForwardTo will forward to the given object path.
    pub ForwardTo: String,

    // Limit the number of returned objects if > 0.
    pub Limit: i32,

    // DiskID contains the disk ID of the disk.
    // Leave empty to not check disk ID.
    pub DiskID: String,
}

impl WalkDirOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 8);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "BaseDir");
        o = msgp::AppendString(o, (&z.BaseDir));
        o = msgp::AppendString(o, "Recursive");
        o = msgp::AppendBool(o, *(&z.Recursive));
        o = msgp::AppendString(o, "ReportNotFound");
        o = msgp::AppendBool(o, *(&z.ReportNotFound));
        o = msgp::AppendString(o, "FilterPrefix");
        o = msgp::AppendString(o, (&z.FilterPrefix));
        o = msgp::AppendString(o, "ForwardTo");
        o = msgp::AppendString(o, (&z.ForwardTo));
        o = msgp::AppendString(o, "Limit");
        o = msgp::AppendInt(o, (*(&z.Limit)) as i64);
        o = msgp::AppendString(o, "DiskID");
        o = msgp::AppendString(o, (&z.DiskID));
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
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "BaseDir" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["BaseDir"])?;
                    z.BaseDir = v.into();
                    bts = r;
                }
                "Recursive" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Recursive"])?;
                    z.Recursive = v;
                    bts = r;
                }
                "ReportNotFound" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["ReportNotFound"])?;
                    z.ReportNotFound = v;
                    bts = r;
                }
                "FilterPrefix" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilterPrefix"])?;
                    z.FilterPrefix = v.into();
                    bts = r;
                }
                "ForwardTo" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ForwardTo"])?;
                    z.ForwardTo = v.into();
                    bts = r;
                }
                "Limit" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Limit"])?;
                    z.Limit = v as _;
                    bts = r;
                }
                "DiskID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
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
