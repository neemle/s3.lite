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
use crate::cmd::xl_storage_format_v2::constants::DELETE_TYPE;
use crate::cmd::xl_storage_format_v2::sys_meta::{decode_versions, decode_xl_headers};
use crate::cmd::xl_storage_format_v2::bytes_version::requested_version_bytes;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version::XlMetaV2Version;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version_header::XlMetaV2VersionHeader;
use crate::cmd::xl_storage_format_v2::file_info_request::FileInfoRequest;
use crate::cmd::xl_storage_format_v2::buf_scan::BufScan;

#[derive(Clone, Debug, Default)]
pub struct XlMetaBuf(pub Vec<u8>);

impl XlMetaBuf {
/// ToFileInfo converts xlMetaV2 into a common FileInfo datastructure
    /// for consumption across callers.
    pub fn to_file_info(&self, volume: &str, path: &str, version_id: &str, all_parts: bool) -> Result<FileInfo> {
        let x = self;
        let uv = requested_version_bytes(version_id)?;
        let (versions, header_v, meta_v, buffer) = decode_xl_headers(&x.0)?;
        let request = FileInfoRequest { volume, path, version_id, incl_free_vers: false, all_parts };
        let mut scan = BufScan {
            header_v,
            meta_v,
            uv,
            header: XlMetaV2VersionHeader::default(),
            succ_mod_time: 0,
            is_latest: true,
            non_free_versions: versions as isize,
            found: false,
            fi: FileInfo::default(),
        };
        let error = decode_versions(buffer, versions, |_: usize, hdr: &[u8], metadata: &[u8]| scan.visit(&request, hdr, metadata));
        if !scan.found {
            if version_id == "" {
                return Err(StorageError::FileNotFound.into());
            }

            return Err(StorageError::FileVersionNotFound.into());
        }
        scan.fi.num_versions = scan.non_free_versions;
        error?;
        Ok(scan.fi)
    }

/// ListVersions lists current versions, and current deleted
    /// versions returns error for unexpected entries.
    /// showPendingDeletes is set to true if ListVersions needs to list objects marked deleted
    /// but waiting to be replicated
    pub fn list_versions(&self, volume: &str, path: &str, all_parts: bool) -> Result<Vec<FileInfo>> {
        let x = self;
        let (vers, _, meta_v, buffer) = decode_xl_headers(&x.0)?;
        let mut succ_mod_time = Timestamp::default();
        let mut is_latest = true;
        let mut destination: Vec<FileInfo> = Vec::with_capacity(vers);
        let mut xl = XlMetaV2Version::default();
        decode_versions(buffer, vers, |_idx: usize, _hdr: &[u8], metadata: &[u8]| -> Result<()> {
            xl.unmarshal_v(meta_v, metadata)?;
            if !xl.valid() {
                return Err(StorageError::FileCorrupt.into());
            }
            let mut file_info = xl.file_info(volume, path, all_parts);
            file_info.is_latest = is_latest;
            file_info.successor_mod_time = succ_mod_time.clone();
            file_info.num_versions = vers as isize;
            is_latest = false;
            succ_mod_time = xl.get_mod_time();

            destination.push(file_info);
            Ok(())
        })?;
        Ok(destination)
    }

/// IsLatestDeleteMarker returns true if latest version is a deletemarker or there are no versions.
    /// Free versions are not versions of the object and are skipped.
    /// If any error occurs false is returned.
    pub fn is_latest_delete_marker(&self) -> bool {
        let x = self;
        let Ok((vers, header_v, _, buffer)) = decode_xl_headers(&x.0) else {
            return false;
        };
        if vers == 0 {
            return true;
        }
        let mut is_delete_marker = true; // only free versions

        let _ = decode_versions(buffer, vers, |_idx: usize, hdr: &[u8], _: &[u8]| -> Result<()> {
            let mut xl = XlMetaV2VersionHeader::default();
            if xl.unmarshal_v(header_v, hdr).is_err() {
                is_delete_marker = false;
                return Err(StorageError::DoneForNow.into());
            }
            if xl.free_version() {
                return Ok(());
            }
            is_delete_marker = xl.type_ == DELETE_TYPE;
            Err(StorageError::DoneForNow.into())
        });
        is_delete_marker
    }

/// AllHidden returns true are no versions that would show up in a listing (ie all free markers)
    /// Optionally also return early if the top version that is not free is a delete marker.
    pub fn all_hidden(&self, top_delete_marker: bool) -> bool {
        let x = self;
        let Ok((vers, header_v, _, buffer)) = decode_xl_headers(&x.0) else {
            return false;
        };
        if vers == 0 {
            return true;
        }
        let mut hidden = true;

        let mut xl = XlMetaV2VersionHeader::default();
        let _ = decode_versions(buffer, vers, |_idx: usize, hdr: &[u8], _: &[u8]| -> Result<()> {
            if xl.unmarshal_v(header_v, hdr).is_err() {
                return Err(StorageError::DoneForNow.into());
            }
            if xl.free_version() {
                // Check next version
                return Ok(());
            }
            hidden = top_delete_marker && xl.type_ == DELETE_TYPE;
            Err(StorageError::DoneForNow.into())
        });
        hidden
    }
}
