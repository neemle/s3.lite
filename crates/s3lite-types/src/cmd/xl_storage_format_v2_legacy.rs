//! PORT OF go-src/cmd/xl-storage-format-v2-legacy.go (236 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use s3lite_msgp as msgp;
use indexmap::IndexMap;

/// t.UTC().Format(time.RFC3339Nano): the fraction has no trailing zeros (chrono's AutoSi writes 0, 3, 6 or 9 digits)
fn goRFC3339Nano(t: &Timestamp) -> String {
    let s = t.to_rfc3339_opts(chrono::SecondsFormat::Nanos, true);
    match s.find('.') {
        Some(dot) => {
            let frac = s[dot + 1..s.len() - 1].trim_end_matches('0');
            if frac.is_empty() { format!("{}Z", &s[..dot]) } else { format!("{}.{}Z", &s[..dot], frac) }
        }
        None => s,
    }
}

/// Rewrites the RFC 3339 timestamp stored under `key` (logical spelling; the upstream spelling is found as well) to UTC.
fn utcTimestampKey(sys: &mut msgp::Nilable<IndexMap<String, Vec<u8>>>, key: &str) {
    let stored = [key.to_string(), MetaPrefix::Upstream.to_stored(key).into_owned()];
    let Some(key) = stored.into_iter().find(|k| sys.contains_key(k)) else {
        return;
    };
    let val = sys[&key].clone();
    if let Ok(tm) = chrono::DateTime::parse_from_rfc3339(&String::from_utf8_lossy(&val)) {
        sys.insert(key, goRFC3339Nano(&Timestamp(tm.with_timezone(&chrono::Utc))).into_bytes());
    }
}

impl xlMetaV2VersionHeader {
    /// unmarshalV unmarshals with a specific header version.
    pub fn unmarshalV<'a>(&mut self, v: u8, bts: &'a [u8]) -> Result<&'a [u8]> {
        let x = self;
        if v == 1 {
            return x.unmarshalV1(bts);
        } else if v == 2 {
            let mut x2 = xlMetaV2VersionHeaderV2 { xlMetaV2VersionHeader: x };
            return x2.UnmarshalMsg(bts);
        } else if v == xlHeaderVersion {
            return x.UnmarshalMsg(bts);
        }
        Err(anyhow::anyhow!("unknown xlHeaderVersion: {}", v))
    }

    /// unmarshalV1 decodes version 1, never released.
    pub fn unmarshalV1<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let x = self;
        let mut bts = bts;
        // Fields absent from the V1 wire format must be reset since the
        // header may be reused across decodes.
        x.Signature = [0u8; 4];
        x.EcN = 0;
        x.EcM = 0;
        let zb0001: u32;
        match msgp::ReadArrayHeaderBytes(bts) {
            Ok((n, rest)) => {
                zb0001 = n;
                bts = rest;
            }
            Err(err) => {
                return Err(msgp::WrapError(err, &[]));
            }
        }
        if zb0001 != 4 {
            return Err(anyhow::Error::new(msgp::ArrayError { Wanted: 4, Got: zb0001 }));
        }
        match msgp::ReadExactBytes(bts, &mut x.VersionID[..]) {
            Ok(rest) => bts = rest,
            Err(err) => {
                return Err(msgp::WrapError(err, &["VersionID"]));
            }
        }
        match msgp::ReadInt64Bytes(bts) {
            Ok((n, rest)) => {
                x.ModTime = n;
                bts = rest;
            }
            Err(err) => {
                return Err(msgp::WrapError(err, &["ModTime"]));
            }
        }
        {
            match msgp::ReadUint8Bytes(bts) {
                Ok((zb0002, rest)) => {
                    bts = rest;
                    x.Type = VersionType(zb0002);
                }
                Err(err) => {
                    return Err(msgp::WrapError(err, &["Type"]));
                }
            }
        }
        {
            match msgp::ReadUint8Bytes(bts) {
                Ok((zb0003, rest)) => {
                    bts = rest;
                    x.Flags = xlFlags(zb0003);
                }
                Err(err) => {
                    return Err(msgp::WrapError(err, &["Flags"]));
                }
            }
        }
        let o = bts;
        Ok(o)
    }
}

impl xlMetaV2Version {
    /// unmarshalV unmarshals with a specific metadata version. The process works with the logical prefix of internal
    /// keys, so the version is returned with it whichever spelling is stored (see `xl_storage_meta_prefix`).
    pub fn unmarshalV<'a>(&mut self, v: u8, bts: &'a [u8]) -> Result<&'a [u8]> {
        let rest = self.unmarshalVRaw(v, bts)?;
        self.rekey(MetaPrefix::S3lite);
        Ok(rest)
    }

    /// unmarshalVRaw is unmarshalV with the keys as stored (for a header that has to match the stored bytes).
    pub fn unmarshalVRaw<'a>(&mut self, v: u8, bts: &'a [u8]) -> Result<&'a [u8]> {
        let j = self;
        if v > xlMetaVersion {
            return Err(anyhow::anyhow!("unknown xlMetaVersion: {}", v));
        }

        // Clear omitempty fields:
        if let Some(o2) = j.ObjectV2.as_mut() {
            if o2.PartIndices.len() > 0 {
                o2.PartIndices.truncate(0);
            }
        }
        let r = j.UnmarshalMsg(bts);

        // Fix inconsistent x-minio-internal-replication-timestamp by converting to UTC.
        // Fixed in version 2 or later
        if r.is_ok() && j.Type == DeleteType && v < 2 {
            if let Some(dm) = j.DeleteMarker.as_mut() {
                utcTimestampKey(&mut dm.MetaSys, &format!("{}{}", ReservedMetadataPrefixLower, ReplicationTimestamp));
                utcTimestampKey(&mut dm.MetaSys, &format!("{}{}", ReservedMetadataPrefixLower, ReplicaTimestamp));
            }
        }

        // Clean up PartEtags on v1
        if let Some(o2) = j.ObjectV2.as_mut() {
            let mut allEmpty = true;
            for tag in o2.PartETags.iter() {
                if tag.len() != 0 {
                    allEmpty = false;
                    break;
                }
            }
            if allEmpty {
                o2.PartETags = msgp::Nilable::nil();
            }
        }
        r
    }
}

/// xlMetaV2VersionHeaderV2 is a version 2 of xlMetaV2VersionHeader before EcN and EcM were added.
pub struct xlMetaV2VersionHeaderV2<'h> {
    pub xlMetaV2VersionHeader: &'h mut xlMetaV2VersionHeader,
}

impl<'h> xlMetaV2VersionHeaderV2<'h> {
    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = &mut *self.xlMetaV2VersionHeader;
        let mut bts = bts;
        z.EcN = 0;
        z.EcM = 0;
        let zb0001: u32;
        match msgp::ReadArrayHeaderBytes(bts) {
            Ok((n, rest)) => {
                zb0001 = n;
                bts = rest;
            }
            Err(err) => {
                return Err(msgp::WrapError(err, &[]));
            }
        }
        if zb0001 != 5 {
            return Err(anyhow::Error::new(msgp::ArrayError { Wanted: 5, Got: zb0001 }));
        }
        match msgp::ReadExactBytes(bts, &mut z.VersionID[..]) {
            Ok(rest) => bts = rest,
            Err(err) => {
                return Err(msgp::WrapError(err, &["VersionID"]));
            }
        }
        match msgp::ReadInt64Bytes(bts) {
            Ok((n, rest)) => {
                z.ModTime = n;
                bts = rest;
            }
            Err(err) => {
                return Err(msgp::WrapError(err, &["ModTime"]));
            }
        }
        match msgp::ReadExactBytes(bts, &mut z.Signature[..]) {
            Ok(rest) => bts = rest,
            Err(err) => {
                return Err(msgp::WrapError(err, &["Signature"]));
            }
        }
        {
            match msgp::ReadUint8Bytes(bts) {
                Ok((zb0002, rest)) => {
                    bts = rest;
                    z.Type = VersionType(zb0002);
                }
                Err(err) => {
                    return Err(msgp::WrapError(err, &["Type"]));
                }
            }
        }
        {
            match msgp::ReadUint8Bytes(bts) {
                Ok((zb0003, rest)) => {
                    bts = rest;
                    z.Flags = xlFlags(zb0003);
                }
                Err(err) => {
                    return Err(msgp::WrapError(err, &["Flags"]));
                }
            }
        }
        let o = bts;
        Ok(o)
    }

    /// DecodeMsg implements msgp.Decodable
    pub fn DecodeMsg(&mut self, dc: &mut msgp::Reader) -> Result<()> {
        let z = &mut *self.xlMetaV2VersionHeader;
        z.EcN = 0;
        z.EcM = 0;
        let zb0001: u32 = match dc.ReadArrayHeader() {
            Ok(n) => n,
            Err(err) => {
                return Err(msgp::WrapError(err, &[]));
            }
        };
        if zb0001 != 5 {
            return Err(anyhow::Error::new(msgp::ArrayError { Wanted: 5, Got: zb0001 }));
        }
        if let Err(err) = dc.ReadExactBytes(&mut z.VersionID[..]) {
            return Err(msgp::WrapError(err, &["VersionID"]));
        }
        match dc.ReadInt64() {
            Ok(n) => z.ModTime = n,
            Err(err) => {
                return Err(msgp::WrapError(err, &["ModTime"]));
            }
        }
        if let Err(err) = dc.ReadExactBytes(&mut z.Signature[..]) {
            return Err(msgp::WrapError(err, &["Signature"]));
        }
        {
            match dc.ReadUint8() {
                Ok(zb0002) => z.Type = VersionType(zb0002),
                Err(err) => {
                    return Err(msgp::WrapError(err, &["Type"]));
                }
            }
        }
        {
            match dc.ReadUint8() {
                Ok(zb0003) => z.Flags = xlFlags(zb0003),
                Err(err) => {
                    return Err(msgp::WrapError(err, &["Flags"]));
                }
            }
        }
        Ok(())
    }
}
