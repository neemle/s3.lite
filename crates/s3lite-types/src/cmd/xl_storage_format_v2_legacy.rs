//! PORT OF go-src/cmd/xl-storage-format-v2-legacy.go (236 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
        // Fields absent from the V1 wire format must be reset since the
        // header may be reused across decodes.
        x.Signature = [0u8; 4];
        x.EcN = 0;
        x.EcM = 0;
        let (zb0001, mut bts) = msgp::ReadArrayHeaderBytes(bts).map_err(|err| msgp::WrapError(err, &[]))?;
        if zb0001 != 4 {
            return Err(anyhow::Error::new(msgp::ArrayError { Wanted: 4, Got: zb0001 }));
        }
        bts = msgp::ReadExactBytes(bts, &mut x.VersionID[..]).map_err(|err| msgp::WrapError(err, &["VersionID"]))?;
        (x.ModTime, bts) = msgp::ReadInt64Bytes(bts).map_err(|err| msgp::WrapError(err, &["ModTime"]))?;
        let (zb0002, rest) = msgp::ReadUint8Bytes(bts).map_err(|err| msgp::WrapError(err, &["Type"]))?;
        x.Type = VersionType(zb0002);
        let (zb0003, rest) = msgp::ReadUint8Bytes(rest).map_err(|err| msgp::WrapError(err, &["Flags"]))?;
        x.Flags = xlFlags(zb0003);
        Ok(rest)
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
        if let Some(o2) = j.ObjectV2.as_mut()
            && o2.PartIndices.len() > 0 {
                o2.PartIndices.truncate(0);
            }
        let r = j.UnmarshalMsg(bts);

        // Fix inconsistent x-minio-internal-replication-timestamp by converting to UTC.
        // Fixed in version 2 or later
        if r.is_ok() && j.Type == DeleteType && v < 2
            && let Some(dm) = j.DeleteMarker.as_mut() {
                utcTimestampKey(&mut dm.MetaSys, &format!("{}{}", ReservedMetadataPrefixLower, ReplicationTimestamp));
                utcTimestampKey(&mut dm.MetaSys, &format!("{}{}", ReservedMetadataPrefixLower, ReplicaTimestamp));
            }

        // Clean up PartEtags on v1
        if let Some(o2) = j.ObjectV2.as_mut()
            && o2.PartETags.iter().all(|tag| tag.len() == 0)
        {
            o2.PartETags = msgp::Nilable::nil();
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
        z.EcN = 0;
        z.EcM = 0;
        let (zb0001, mut bts) = msgp::ReadArrayHeaderBytes(bts).map_err(|err| msgp::WrapError(err, &[]))?;
        if zb0001 != 5 {
            return Err(anyhow::Error::new(msgp::ArrayError { Wanted: 5, Got: zb0001 }));
        }
        bts = msgp::ReadExactBytes(bts, &mut z.VersionID[..]).map_err(|err| msgp::WrapError(err, &["VersionID"]))?;
        (z.ModTime, bts) = msgp::ReadInt64Bytes(bts).map_err(|err| msgp::WrapError(err, &["ModTime"]))?;
        bts = msgp::ReadExactBytes(bts, &mut z.Signature[..]).map_err(|err| msgp::WrapError(err, &["Signature"]))?;
        let (zb0002, rest) = msgp::ReadUint8Bytes(bts).map_err(|err| msgp::WrapError(err, &["Type"]))?;
        z.Type = VersionType(zb0002);
        let (zb0003, rest) = msgp::ReadUint8Bytes(rest).map_err(|err| msgp::WrapError(err, &["Flags"]))?;
        z.Flags = xlFlags(zb0003);
        Ok(rest)
    }

    /// DecodeMsg implements msgp.Decodable
    pub fn DecodeMsg(&mut self, dc: &mut msgp::Reader) -> Result<()> {
        let z = &mut *self.xlMetaV2VersionHeader;
        z.EcN = 0;
        z.EcM = 0;
        let zb0001: u32 = dc.ReadArrayHeader().map_err(|err| msgp::WrapError(err, &[]))?;
        if zb0001 != 5 {
            return Err(anyhow::Error::new(msgp::ArrayError { Wanted: 5, Got: zb0001 }));
        }
        dc.ReadExactBytes(&mut z.VersionID[..]).map_err(|err| msgp::WrapError(err, &["VersionID"]))?;
        z.ModTime = dc.ReadInt64().map_err(|err| msgp::WrapError(err, &["ModTime"]))?;
        dc.ReadExactBytes(&mut z.Signature[..]).map_err(|err| msgp::WrapError(err, &["Signature"]))?;
        z.Type = VersionType(dc.ReadUint8().map_err(|err| msgp::WrapError(err, &["Type"]))?);
        z.Flags = xlFlags(dc.ReadUint8().map_err(|err| msgp::WrapError(err, &["Flags"]))?);
        Ok(())
    }
}
