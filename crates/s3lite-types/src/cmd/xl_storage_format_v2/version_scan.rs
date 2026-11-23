use crate::prelude::Result;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v2::sys_meta::time_unix_nano;
use crate::cmd::xl_storage_format_v2::XlMetaV2Version;
use crate::cmd::xl_storage_format_v2::XlMetaV2ShallowVersion;
use crate::cmd::xl_storage_format_v2::XlMetaV2;
use crate::cmd::xl_storage_format_v2::FileInfoRequest;

/// The state of the walk over the versions of an xl.meta looking for the requested one.
pub(super) struct VersionScan {
    pub(super) fi: FileInfo,
    pub(super) succ_mod_time: i64,
    pub(super) is_latest: bool,
    pub(super) non_free_versions: isize,
    /// The latest free version, returned when no non-free version remains.
    pub(super) free_fi: Option<FileInfo>,
    pub(super) found: bool,
}

impl VersionScan {
pub(super) fn new(versions: usize) -> Self {
        Self {
            fi: FileInfo::default(),
            succ_mod_time: 0,
            is_latest: true,
            non_free_versions: versions as isize,
            free_fi: None,
            found: false,
        }
    }

pub(super) fn visit(&mut self, x: &XlMetaV2, ver: &XlMetaV2ShallowVersion, request: &FileInfoRequest, uv: [u8; 16]) -> Result<()> {
        let header = &ver.header;
        // skip listing free-version unless explicitly requested via versionID
        if header.free_version() {
            self.non_free_versions -= 1;
            // remember the latest free version; will return this FileInfo if no non-free version remain
            if request.incl_free_vers && self.free_fi.is_none() {
                self.free_fi = x.free_version_file_info(ver, request);
            }

            if header.version_id != uv {
                return Ok(());
            }
        }
        if self.found {
            return Ok(());
        }

        // We need a specific version, skip...
        if request.version_id != "" && uv != header.version_id {
            self.is_latest = false;
            self.succ_mod_time = header.mod_time;
            return Ok(());
        }

        // We found what we need.
        self.found = true;
        let mut version = XlMetaV2Version::default();
        version.unmarshal_v(x.meta_v, &ver.meta)?;
        self.fi = version.to_file_info(request.volume, request.path, request.all_parts)?;
        self.fi.is_latest = self.is_latest;
        if self.succ_mod_time != 0 {
            self.fi.successor_mod_time = time_unix_nano(self.succ_mod_time);
        }
        Ok(())
    }

pub(super) fn into_result(self, request: &FileInfoRequest) -> Result<FileInfo> {
        if self.found {
            let mut file_info = self.fi;
            file_info.num_versions = self.non_free_versions;
            return Ok(file_info);
        }
        if request.version_id != "" {
            return Err(StorageError::FileVersionNotFound.into());
        }
        if request.incl_free_vers
            && let Some(free_fi) = self.free_fi
        {
            return Ok(free_fi);
        }
        Err(StorageError::FileNotFound.into())
    }
}
