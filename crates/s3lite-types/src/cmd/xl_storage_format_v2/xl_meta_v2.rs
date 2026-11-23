use s3lite_msgp as msgp;
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::cmd::xl_storage_format_v1::{ObjectPartInfo, XlMetaV1Object, is_xl_meta_erasure_info_valid};
use crate::prelude::Result;
use s3lite_kernel::domain::kernel::metaprefix::{
    MetaPrefix, has_internal_prefix, has_internal_prefix_longer, to_logical,
};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use indexmap::IndexMap;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_utils::{corrupt_guard, hash_deterministic_bytes, hash_deterministic_string};
use crate::reloc::ilm::{
    TRANSITIONED_OBJECT_NAME, TRANSITIONED_VERSION_ID, TRANSITION_STATUS, TRANSITION_TIER,
    is_restored_object_on_disk,
};
use crate::reloc::misc::get_internal_replication_state;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::collections::HashMap;
use crate::internal::bucket::{lifecycle, replication};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::cmd::xl_storage_meta_prefix::XlMetaSettings;
use crate::reloc::erasure::{
    TIER_FVID, TIER_FV_MARKER, VERSION_PURGE_STATUS_KEY, X_SRV_DATA_MOV, X_SRV_HEALING,
    parse_internal_replication_state,
};
use crate::reloc::replication::{REPLICATION_STATUS, REPLICATION_TIMESTAMP, REPLICA_STATUS, REPLICA_TIMESTAMP, equals};
use crate::internal::bpool;
use crate::internal::config::storageclass;
use crate::cmd::subsys_log::storage_log_if;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use crate::cmd::xl_storage_delete_marker::delete_marker_metadata;
use crate::domain::types::typed_errors::RequestError;
use crate::cmd::xl_storage_format_v2::constants::{DELETE_TYPE, OBJECT_TYPE, XL_META_VERSION};
use crate::cmd::xl_storage_format_v2::sys_meta::{check_xl2_v1, decode_versions, decode_xl_headers, has_compressed_part_index, is_indexed_meta_v2, is_xl2_v1_format, time_unix_nano};
use crate::cmd::xl_storage_format_v2::bytes_version::{clear_small_part_indices, skip_verified_legacy_crc};
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version::XlMetaV2Version;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_shallow_version::XlMetaV2ShallowVersion;
use crate::cmd::xl_storage_format_v2::xl_meta_buf::XlMetaBuf;

//msgp:ignore xlMetaV2 xlMetaV2ShallowVersion

#[derive(Clone, Debug, Default)]
pub struct XlMetaV2 {
    pub versions: Vec<XlMetaV2ShallowVersion>,

    // data will contain raw data if any.
    // data will be one or more versions indexed by versionID.
    // To remove all data set to nil.
    pub data: XlMetaInlineData,

    // metadata version.
    pub meta_v: u8,

    // What this xl.meta writes: the prefix of internal metadata keys (versions are rewritten to it when encoded), the
    // release stamp of the versions it adds and the limit of versions per object. The drive that loads the xl.meta sets it.
    pub settings: XlMetaSettings,
}

impl XlMetaV2 {
/// LoadOrConvert will load the metadata in the buffer.
    /// If this is a legacy format, it will automatically be converted to XLV2.
    pub fn load_or_convert(&mut self, buffer: &[u8]) -> Result<()> {
        // a damaged xl.meta is a corrupt file for this drive, never a panic (see corruptGuard)
        corrupt_guard(|| self.load_or_convert_unguarded(buffer))
    }

pub(super) fn load_or_convert_unguarded(&mut self, buffer: &[u8]) -> Result<()> {
        let x = self;
        if is_xl2_v1_format(buffer) {
            return x.load(buffer);
        }

        let xl_meta: XlMetaV1Object = match serde_json::from_slice(buffer) {
            Ok(meta) => meta,
            Err(_) => return Err(StorageError::FileCorrupt.into()),
        };
        if x.versions.len() > 0 {
            x.versions.truncate(0);
        }
        x.data = XlMetaInlineData::default();
        x.meta_v = XL_META_VERSION;
        x.add_legacy(xl_meta)
    }

/// Load all versions of the stored data.
    /// Note that references to the incoming buffer will be kept.
    pub fn load(&mut self, buffer: &[u8]) -> Result<()> {
        corrupt_guard(|| self.load_unguarded(buffer))
    }

pub(super) fn load_unguarded(&mut self, buffer: &[u8]) -> Result<()> {
        let x = self;
        let (metadata, data) = is_indexed_meta_v2(buffer)?;
        if let Some(metadata) = metadata {
            return x.load_indexed(metadata, data);
        }
        // Convert older format.
        x.load_legacy(buffer)
    }

pub(crate) fn load_indexed(&mut self, buffer: XlMetaBuf, data: XlMetaInlineData) -> Result<()> {
        let x = self;
        let (versions, header_v, meta_v, buffer) = decode_xl_headers(&buffer.0)?;
        if x.versions.capacity() < versions {
            x.versions = Vec::with_capacity(versions + 1);
        }
        x.versions.resize(versions, XlMetaV2ShallowVersion::default());
        x.data = data;
        x.meta_v = meta_v;
        decode_versions(buffer, versions, |i: usize, hdr: &[u8], metadata: &[u8]| -> Result<()> {
            x.versions[i].header.unmarshal_v(header_v, hdr)?;
            x.versions[i].meta = metadata.to_vec();

            // Fix inconsistent compression index due to upstream issue 20575
            // First search marshaled content for encoded values.
            // We have bumped metaV to make this check cheaper.
            if meta_v < 3 && x.versions[i].header.type_ == OBJECT_TYPE && has_compressed_part_index(metadata) {
                x.fix_inconsistent_part_index(i);
            }

            // Fix inconsistent x-minio-internal-replication-timestamp by loading and reindexing.
            if meta_v < 2 && x.versions[i].header.type_ == DELETE_TYPE {
                x.reindex_delete_marker_timestamps(i);
            }
            Ok(())
        })
    }

/// Re-encodes the version at idx into the shallow version when the encoding goes fine.
    pub(super) fn reindex_version(&mut self, index: usize, version: XlMetaV2Version) {
        let meta_len = self.versions[index].meta.len();
        let version = version.for_storage(self.settings.meta_prefix);
        self.versions[index].meta = version.encode_msg(Vec::with_capacity(meta_len + 10));
        self.versions[index].header = version.header();
    }

/// Clears the compression indexes written by the releases between 2023-12-02 and 2024-10-29 (upstream issue
    /// 20575) of the object version at idx, when it is a likely candidate.
    pub(super) fn fix_inconsistent_part_index(&mut self, index: usize) {
        // Likely candidate...
        let Ok(mut version) = self.get_idx(index as isize) else {
            return;
        };
        // Check write date...
        // RELEASE.2023-12-02T10-51-33Z -> RELEASE.2024-10-29T16-01-48Z
        const DATE_START: u64 = 1701471618;
        const DATE_END: u64 = 1730156418;
        if version.written_by_version <= DATE_START || version.written_by_version >= DATE_END {
            return;
        }
        let Some(o2) = version.object_v2.as_mut().filter(|object| object.part_indices.len() > 0) else {
            return;
        };
        if clear_small_part_indices(o2) {
            // Reindex since it was changed.
            self.reindex_version(index, version);
        }
    }

/// Reindexes the delete marker at idx when it carries a replication timestamp, so that it is stored as UTC.
    pub(super) fn reindex_delete_marker_timestamps(&mut self, index: usize) {
        // load (and convert) version.
        let Ok(version) = self.get_idx(index as isize) else {
            return;
        };
        // Only reindex if set.
        let marker_sys = &version.delete_marker.as_ref().unwrap().meta_sys;
        let ok1 = marker_sys.contains_key(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_TIMESTAMP));
        let ok2 = marker_sys.contains_key(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICA_TIMESTAMP));
        if ok1 || ok2 {
            self.reindex_version(index, version);
        }
    }

/// loadLegacy will load content prior to v1.3
    /// Note that references to the incoming buffer will be kept.
    pub(crate) fn load_legacy(&mut self, buffer: &[u8]) -> Result<()> {
        let x = self;
        let all_meta = x.read_legacy_meta(buffer)?;
        // bts will shrink as we decode.
        let mut bytes: &[u8] = &all_meta;
        let mut zb0001: u32;
        (zb0001, bytes) =
            msgp::read_map_header_bytes(bytes).map_err(|error| msgp::wrap_error(error, &["loadLegacy.ReadMapHeader"]))?;

        let mut temporary = XlMetaV2Version::default();
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) =
                msgp::read_map_key_zc(bytes).map_err(|error| msgp::wrap_error(error, &["loadLegacy.ReadMapKey"]))?;
            bytes = rest;
            bytes = match msgp::unsafe_string(field) {
                "Versions" => x.read_legacy_versions(&all_meta, bytes, &mut temporary)?,
                _ => msgp::skip(bytes).map_err(|error| msgp::wrap_error(error, &["loadLegacy.Skip"]))?,
            };
        }
        x.meta_v = 1; // Fixed for legacy conversions.
        x.sort_by_mod_time();
        Ok(())
    }

/// Returns the metadata of a legacy (before v1.3) xl.meta, and keeps its inline data (v1.1 and later).
    pub(super) fn read_legacy_meta(&mut self, buffer: &[u8]) -> Result<Vec<u8>> {
        let (buffer, major, minor) = check_xl2_v1(buffer).map_err(|error| anyhow!("xlMetaV2.Load {}", error))?;
        match (major, minor) {
            (1, 0) => Ok(buffer.to_vec()),
            (1, 1 | 2) => {
                let (payload, mut buffer) = msgp::read_bytes_zc(buffer)
                    .map_err(|error| anyhow!("xlMetaV2.Load version({}), bufLen({}) {}", minor, buffer.len(), error))?;
                if minor >= 2 {
                    buffer = skip_verified_legacy_crc(payload, buffer, minor)?;
                }

                // Add remaining data.
                self.data = XlMetaInlineData(buffer.to_vec());
                if let Err(error) = self.data.validate() {
                    self.data.repair();
                    let entries = self.data.entries();
                    let message =
                        anyhow!("xlMetaV2.Load: data validation failed: {}. {} entries after repair", error, entries);
                    storage_log_if(&GLOBAL_CONTEXT, Some(&message), &[]);
                }
                Ok(payload.to_vec())
            }
            // Files from 1.3 on are indexed and never come here.
            _ => Err(anyhow!("unknown major metadata version")),
        }
    }

/// Decodes the legacy "Versions" array at the start of bts and returns what follows it. `allMeta` is the whole
    /// legacy metadata that bts is a tail of: the shallow versions reference the marshaled data.
    pub(super) fn read_legacy_versions<'a>(
        &mut self,
        all_meta: &'a [u8],
        bytes: &'a [u8],
        temporary: &mut XlMetaV2Version,
    ) -> Result<&'a [u8]> {
        let (zb0002, mut bytes) =
            msgp::read_array_header_bytes(bytes).map_err(|error| msgp::wrap_error(error, &["Versions"]))?;
        if self.versions.capacity() >= zb0002 as usize {
            self.versions.resize(zb0002 as usize, XlMetaV2ShallowVersion::default());
        } else {
            self.versions = vec![XlMetaV2ShallowVersion::default(); zb0002 as usize];
        }
        for za0001 in 0..self.versions.len() {
            let start = all_meta.len() - bytes.len();
            bytes = temporary
                .unmarshal_v_raw(1, bytes)
                .map_err(|error| msgp::wrap_error(error, &["Versions", &za0001.to_string()]))?;
            let end = all_meta.len() - bytes.len();
            // We reference the marshaled data, so we don't have to re-marshal.
            self.versions[za0001] = XlMetaV2ShallowVersion { header: temporary.header(), meta: all_meta[start..end].to_vec() };
        }
        Ok(bytes)
    }

/// latestModtime returns the modtime of the latest version.
    pub fn latest_modtime(&self) -> Timestamp {
        let x = self;
        if x.versions.len() == 0 {
            return Timestamp::default();
        }
        time_unix_nano(x.versions[0].header.mod_time)
    }

/// isLatestDeleteMarker returns true if the latest version that is not a free
    /// version is a delete marker, or if there is none.
    pub fn is_latest_delete_marker(&self) -> bool {
        let x = self;
        for ver in x.versions.iter() {
            if !ver.header.free_version() {
                return ver.header.type_ == DELETE_TYPE;
            }
        }
        true
    }

pub(crate) fn insert_version(&mut self, ver: XlMetaV2Version) -> Result<()> {
        let x = self;
        let ver = ver.for_storage(x.settings.meta_prefix);
        let mod_time = ver.get_mod_time().unix_nanos();
        if !ver.valid() {
            return Err(anyhow!("attempted to add invalid version"));
        }
        let encoded = ver.encode_msg(Vec::new());

        // returns error if we have exceeded configured object max versions
        if (x.versions.len() + 1) as i64 > x.settings.max_versions {
            return Err(StorageError::MaxVersionsExceeded.into());
        }

        // Linear search, we likely have to insert at front. The oldest version goes to the end.
        let position = x.versions.iter().position(|existing| existing.header.mod_time <= mod_time).unwrap_or(x.versions.len());
        x.versions.insert(position, XlMetaV2ShallowVersion { header: ver.header(), meta: encoded });
        Ok(())
    }
}
