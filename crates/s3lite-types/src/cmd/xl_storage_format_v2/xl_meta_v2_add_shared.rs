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
use crate::cmd::xl_storage_format_v2::constants::{DELETE_TYPE, LEGACY_TYPE, OBJECT_TYPE};
use crate::cmd::xl_storage_format_v2::sys_meta::uuid_string;
use crate::cmd::xl_storage_format_v2::bytes_version::{apply_metadata_update, new_object_version, requested_version_bytes, version_id_bytes};
use crate::cmd::xl_storage_format_v2::xl_meta_v2_delete_marker::XlMetaV2DeleteMarker;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version::XlMetaV2Version;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_shallow_version::XlMetaV2ShallowVersion;
use crate::cmd::xl_storage_format_v2::xl_meta_v2::XlMetaV2;
use crate::cmd::xl_storage_format_v2::xl_meta_data_dir_decoder::XlMetaDataDirDecoder;
use crate::cmd::xl_storage_format_v2::file_info_request::FileInfoRequest;
use crate::cmd::xl_storage_format_v2::version_scan::VersionScan;

impl XlMetaV2 {
/// UpdateObjectVersion updates metadata and modTime for a given
    /// versionID, NOTE: versionID must be valid and should exist -
    /// and must not be a DeleteMarker or legacy object, if no
    /// versionID is specified 'null' versionID is updated instead.
    ///
    /// It is callers responsibility to set correct versionID, this
    /// function shouldn't be further extended to update immutable
    /// values such as ErasureInfo, ChecksumInfo.
    ///
    /// Metadata is only updated to new values, existing values
    /// stay as is, if you wish to update all values you should
    /// update all metadata freshly before calling this function
    /// in-case you wish to clear existing metadata.
    pub fn update_object_version(&mut self, file_info: FileInfo) -> Result<()> {
        let x = self;
        let mut file_info = file_info;
        if file_info.version_id == "" {
            // this means versioning is not yet
            // enabled or suspend i.e all versions
            // are basically default value i.e "null"
            file_info.version_id = NULL_VERSION_ID.to_string();
        }

        let uv = version_id_bytes(&file_info.version_id)?;

        for i in 0..x.versions.len() {
            if x.versions[i].header.version_id != uv {
                continue;
            }
            let htype = x.versions[i].header.type_;
            if htype == LEGACY_TYPE || htype == DELETE_TYPE {
                return Err(RequestError::MethodNotAllowed.into());
            } else if htype == OBJECT_TYPE {
                let mut ver = x.get_idx(i as isize)?;
                apply_metadata_update(ver.object_v2.as_mut().unwrap(), &file_info);
                x.replace_version(i, ver);
                return Ok(());
            }
        }

        Err(StorageError::FileVersionNotFound.into())
    }

/// AddVersion adds a new version
    pub fn add_version(&mut self, file_info: FileInfo) -> Result<()> {
        let x = self;
        let mut file_info = file_info;
        // Refuse to persist metadata no shard size can be derived from. This is the
        // single funnel every version write passes through, so rejecting here keeping
        // the poison off disk rather than relying on every reader to cope with it.
        if file_info.has_negative_part_size() {
            return Err(StorageError::FileCorrupt.into());
        }

        if file_info.version_id == "" {
            // this means versioning is not yet
            // enabled or suspend i.e all versions
            // are basically default value i.e "null"
            file_info.version_id = NULL_VERSION_ID.to_string();
        }

        let uv = version_id_bytes(&file_info.version_id)?;

        let mut dd = [0u8; 16];
        if file_info.data_dir != "" {
            dd = *uuid::Uuid::parse_str(&file_info.data_dir)?.as_bytes();
        }

        let ventry = x.new_version_entry(&file_info, uv, dd);
        if !ventry.valid() {
            return Err(anyhow!("internal error: invalid version entry generated"));
        }

        // Check if we should replace first. Replacing a legacy version converts it into a new ObjectType: this
        // means that we are basically purging the `null` version of the object. A delete marker is replaced with
        // proper object data type as well, this is not S3 complaint behavior but kept here for future flexibility.
        let replaceable = [LEGACY_TYPE, OBJECT_TYPE, DELETE_TYPE];
        let replace = x.versions.iter().position(|version| version.header.version_id == uv && replaceable.contains(&version.header.type_));
        if let Some(i) = replace {
            x.replace_version(i, ventry);
            return Ok(());
        }

        // We did not find it, add it.
        x.insert_version(ventry)
    }

/// The version entry that AddVersion stores for fi; an object version also saves the inline data of fi.
    pub(super) fn new_version_entry(&mut self, file_info: &FileInfo, uv: [u8; 16], dd: [u8; 16]) -> XlMetaV2Version {
        let mut ventry = XlMetaV2Version {
            written_by_version: self.settings.version_unix,
            ..Default::default()
        };

        if file_info.deleted {
            ventry.type_ = DELETE_TYPE;
            ventry.delete_marker = Some(Box::new(XlMetaV2DeleteMarker {
                version_id: uv,
                mod_time: file_info.mod_time.unix_nanos(),
                meta_sys: msgp::Nilable::new(delete_marker_metadata(file_info.clone()).into_iter().collect()),
            }));
        } else {
            ventry.type_ = OBJECT_TYPE;
            ventry.object_v2 = Some(Box::new(new_object_version(file_info, uv, dd)));
            // If asked to save data.
            let fi_data_len = file_info.data.as_ref().map_or(0, std::vec::Vec::len);
            if fi_data_len > 0 || file_info.size == 0 {
                self.data.replace(&file_info.version_id, file_info.data.as_deref().unwrap_or(&[]));
            }
        }
        ventry
    }

pub(crate) fn shared_data_dir_count(&self, version_id: [u8; 16], data_dir: [u8; 16]) -> usize {
        let x = self;
        // v2 object is inlined, if it is skip dataDir share check.
        if x.data.entries() > 0 && x.data.find(&uuid_string(version_id)).is_some() {
            return 0;
        }
        let mut same_data_dir_count = 0;
        let mut decoded = XlMetaDataDirDecoder::default();
        for version in x.versions.iter() {
            if version.header.type_ != OBJECT_TYPE || version.header.version_id == version_id || !version.header.uses_data_dir() {
                continue;
            }
            if decoded.unmarshal_msg(&version.meta).is_err()
                || decoded.object_v2.as_ref().is_none_or(|object| object.data_dir != data_dir)
            {
                continue;
            }
            same_data_dir_count += 1;
        }
        same_data_dir_count
    }

pub fn shared_data_dir_count_str(&self, version_id: &str, data_dir: &str) -> usize {
        let x = self;
        let mut version_id = version_id;
        let mut uv = [0u8; 16];
        if version_id == NULL_VERSION_ID {
            version_id = "";
        }
        if version_id != "" {
            match uuid::Uuid::parse_str(version_id) {
                Ok(uuid) => uv = *uuid.as_bytes(),
                Err(_) => return 0,
            }
        }
        let ddir = match uuid::Uuid::parse_str(data_dir) {
            Ok(uuid) => *uuid.as_bytes(),
            Err(_) => return 0,
        };
        x.shared_data_dir_count(uv, ddir)
    }

/// AddLegacy adds a legacy version, is only called when no prior
    /// versions exist, safe to use it by only one function in xl-storage(RenameData)
    pub fn add_legacy(&mut self, legacy: XlMetaV1Object) -> Result<()> {
        let x = self;
        let mut legacy = legacy;
        if !legacy.valid() {
            return Err(StorageError::FileCorrupt.into());
        }
        legacy.version_id = NULL_VERSION_ID.to_string();

        x.insert_version(XlMetaV2Version { object_v1: Some(Box::new(legacy)), type_: LEGACY_TYPE, written_by_version: x.settings.version_unix, ..Default::default() })
    }

/// ToFileInfo converts xlMetaV2 into a common FileInfo datastructure for consumption across callers: the version
    /// the request asks for (the latest one for an empty id).
    pub fn to_file_info_for(&self, request: &FileInfoRequest) -> Result<FileInfo> {
        let x = self;
        let uv = requested_version_bytes(request.version_id)?;
        let mut scan = VersionScan::new(x.versions.len());
        for ver in x.versions.iter() {
            scan.visit(x, ver, request, uv)?;
        }
        scan.into_result(request)
    }

/// ListVersions lists current versions, and current deleted
    /// versions returns error for unexpected entries.
    /// showPendingDeletes is set to true if ListVersions needs to list objects marked deleted
    /// but waiting to be replicated
    pub fn list_versions(&self, volume: &str, path: &str, all_parts: bool) -> Result<Vec<FileInfo>> {
        let x = self;
        let mut versions: Vec<FileInfo> = Vec::with_capacity(x.versions.len());

        let mut destination = XlMetaV2Version::default();
        for version in x.versions.iter() {
            destination.unmarshal_v(x.meta_v, &version.meta)?;
            let mut file_info = destination.to_file_info(volume, path, all_parts)?;
            file_info.num_versions = x.versions.len() as isize;
            versions.push(file_info);
        }

        for i in 0..versions.len() {
            versions[i].num_versions = versions.len() as isize;
            if i > 0 {
                versions[i].successor_mod_time = versions[i - 1].mod_time.clone();
            }
        }
        if versions.len() > 0 {
            versions[0].is_latest = true;
        }
        Ok(versions)
    }
}

impl XlMetaV2 {
/// The FileInfo of a free version, as the latest free version remaining. Decoding errors give None, which
    /// ends up as StorageError::FileNotFound.
    pub(super) fn free_version_file_info(&self, ver: &XlMetaV2ShallowVersion, request: &FileInfoRequest) -> Option<FileInfo> {
        let mut free_ver = XlMetaV2Version::default();
        free_ver.unmarshal_v(self.meta_v, &ver.meta).ok()?;
        let mut free_fi = free_ver.to_file_info(request.volume, request.path, request.all_parts).ok()?;
        free_fi.is_latest = true; // when this is returned, it would be the latest free version remaining.
        Some(free_fi)
    }
}
