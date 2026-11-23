//! PORT OF go-src/cmd/xl-storage-format-v2-legacy.go (236 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, VersionType, XL_HEADER_VERSION, XL_META_VERSION, XlFlags, XlMetaV2Version,
    XlMetaV2VersionHeader, rfc3339_nano,
};
use crate::prelude::Result;
use crate::reloc::replication::{REPLICATION_TIMESTAMP, REPLICA_TIMESTAMP};
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_msgp as msgp;
use indexmap::IndexMap;

/// Rewrites the RFC 3339 timestamp stored under `key` (logical spelling; the upstream spelling is found as well) to UTC.
fn utc_timestamp_key(sys: &mut msgp::Nilable<IndexMap<String, Vec<u8>>>, key: &str) {
    let stored = [key.to_string(), MetaPrefix::Upstream.to_stored(key).into_owned()];
    let Some(key) = stored.into_iter().find(|k| sys.contains_key(k)) else {
        return;
    };
    let value = sys[&key].clone();
    if let Ok(tm) = chrono::DateTime::parse_from_rfc3339(&String::from_utf8_lossy(&value)) {
        sys.insert(key, rfc3339_nano(&Timestamp(tm.with_timezone(&chrono::Utc))).into_bytes());
    }
}

impl XlMetaV2VersionHeader {
    /// unmarshalV unmarshals with a specific header version.
    pub fn unmarshal_v<'a>(&mut self, version: u8, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let x = self;
        if version == 1 {
            return x.unmarshal_v1(bytes);
        } else if version == 2 {
            let mut x2 = XlMetaV2VersionHeaderV2 { xl_meta_v2_version_header: x };
            return x2.unmarshal_msg(bytes);
        } else if version == XL_HEADER_VERSION {
            return x.unmarshal_msg(bytes);
        }
        Err(anyhow::anyhow!("unknown xlHeaderVersion: {}", version))
    }

    /// unmarshalV1 decodes version 1, never released.
    pub(crate) fn unmarshal_v1<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let x = self;
        // Fields absent from the V1 wire format must be reset since the
        // header may be reused across decodes.
        x.signature = [0u8; 4];
        x.ec_n = 0;
        x.ec_m = 0;
        let (zb0001, mut bytes) = msgp::read_array_header_bytes(bytes).map_err(|err| msgp::wrap_error(err, &[]))?;
        if zb0001 != 4 {
            return Err(anyhow::Error::new(msgp::ArrayError { wanted: 4, got: zb0001 }));
        }
        bytes = msgp::read_exact_bytes(bytes, &mut x.version_id[..]).map_err(|err| msgp::wrap_error(err, &["VersionID"]))?;
        (x.mod_time, bytes) = msgp::read_int64_bytes(bytes).map_err(|err| msgp::wrap_error(err, &["ModTime"]))?;
        let (zb0002, rest) = msgp::read_uint8_bytes(bytes).map_err(|err| msgp::wrap_error(err, &["Type"]))?;
        x.type_ = VersionType(zb0002);
        let (zb0003, rest) = msgp::read_uint8_bytes(rest).map_err(|err| msgp::wrap_error(err, &["Flags"]))?;
        x.flags = XlFlags(zb0003);
        Ok(rest)
    }
}

impl XlMetaV2Version {
    /// unmarshalV unmarshals with a specific metadata version. The process works with the logical prefix of internal
    /// keys, so the version is returned with it whichever spelling is stored (see `xl_storage_meta_prefix`).
    pub fn unmarshal_v<'a>(&mut self, version: u8, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let rest = self.unmarshal_v_raw(version, bytes)?;
        self.rekey(MetaPrefix::S3lite);
        Ok(rest)
    }

    /// unmarshalVRaw is unmarshalV with the keys as stored (for a header that has to match the stored bytes).
    pub(crate) fn unmarshal_v_raw<'a>(&mut self, version: u8, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let j = self;
        if version > XL_META_VERSION {
            return Err(anyhow::anyhow!("unknown xlMetaVersion: {}", version));
        }

        // Clear omitempty fields:
        if let Some(o2) = j.object_v2.as_mut()
            && o2.part_indices.len() > 0 {
                o2.part_indices.truncate(0);
            }
        let result = j.unmarshal_msg(bytes);

        // Fix inconsistent x-minio-internal-replication-timestamp by converting to UTC.
        // Fixed in version 2 or later
        if result.is_ok() && j.type_ == DELETE_TYPE && version < 2
            && let Some(dm) = j.delete_marker.as_mut() {
                utc_timestamp_key(&mut dm.meta_sys, &format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_TIMESTAMP));
                utc_timestamp_key(&mut dm.meta_sys, &format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICA_TIMESTAMP));
            }

        // Clean up PartEtags on v1
        if let Some(o2) = j.object_v2.as_mut()
            && o2.part_e_tags.iter().all(|tag| tag.len() == 0)
        {
            o2.part_e_tags = msgp::Nilable::nil();
        }
        result
    }
}

/// xlMetaV2VersionHeaderV2 is a version 2 of xlMetaV2VersionHeader before EcN and EcM were added.
pub(crate) struct XlMetaV2VersionHeaderV2<'h> {
    pub xl_meta_v2_version_header: &'h mut XlMetaV2VersionHeader,
}

impl<'h> XlMetaV2VersionHeaderV2<'h> {
    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = &mut *self.xl_meta_v2_version_header;
        z.ec_n = 0;
        z.ec_m = 0;
        let (zb0001, mut bytes) = msgp::read_array_header_bytes(bytes).map_err(|err| msgp::wrap_error(err, &[]))?;
        if zb0001 != 5 {
            return Err(anyhow::Error::new(msgp::ArrayError { wanted: 5, got: zb0001 }));
        }
        bytes = msgp::read_exact_bytes(bytes, &mut z.version_id[..]).map_err(|err| msgp::wrap_error(err, &["VersionID"]))?;
        (z.mod_time, bytes) = msgp::read_int64_bytes(bytes).map_err(|err| msgp::wrap_error(err, &["ModTime"]))?;
        bytes = msgp::read_exact_bytes(bytes, &mut z.signature[..]).map_err(|err| msgp::wrap_error(err, &["Signature"]))?;
        let (zb0002, rest) = msgp::read_uint8_bytes(bytes).map_err(|err| msgp::wrap_error(err, &["Type"]))?;
        z.type_ = VersionType(zb0002);
        let (zb0003, rest) = msgp::read_uint8_bytes(rest).map_err(|err| msgp::wrap_error(err, &["Flags"]))?;
        z.flags = XlFlags(zb0003);
        Ok(rest)
    }

}
