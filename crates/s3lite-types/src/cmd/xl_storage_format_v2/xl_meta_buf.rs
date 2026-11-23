use s3lite_time::Timestamp;
use crate::prelude::Result;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v2::DELETE_TYPE;
use crate::cmd::xl_storage_format_v2::sys_meta::{decode_versions, decode_xl_headers};
use crate::cmd::xl_storage_format_v2::bytes_version::requested_version_bytes;
use crate::cmd::xl_storage_format_v2::XlMetaV2Version;
use crate::cmd::xl_storage_format_v2::XlMetaV2VersionHeader;
use crate::cmd::xl_storage_format_v2::FileInfoRequest;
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
