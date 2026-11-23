use crate::prelude::Result;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::xl_storage_format_v2::sys_meta::time_unix_nano;
use crate::cmd::xl_storage_format_v2::XlMetaV2Version;
use crate::cmd::xl_storage_format_v2::XlMetaV2VersionHeader;
use crate::cmd::xl_storage_format_v2::FileInfoRequest;

/// The state of the walk over the versions of an indexed xl.meta looking for the requested one.
pub(super) struct BufScan {
    pub(super) header_v: u8,
    pub(super) meta_v: u8,
    pub(super) uv: [u8; 16],
    pub(super) header: XlMetaV2VersionHeader,
    pub(super) succ_mod_time: i64,
    pub(super) is_latest: bool,
    pub(super) non_free_versions: isize,
    pub(super) found: bool,
    pub(super) fi: FileInfo,
}

impl BufScan {
pub(super) fn visit(&mut self, request: &FileInfoRequest, hdr: &[u8], metadata: &[u8]) -> Result<()> {
        self.header.unmarshal_v(self.header_v, hdr)?;

        // skip listing free-version unless explicitly requested via versionID
        if self.header.free_version() {
            self.non_free_versions -= 1;
            if self.header.version_id != self.uv {
                return Ok(());
            }
        }
        if self.found {
            return Ok(());
        }

        // We need a specific version, skip...
        if request.version_id != "" && self.uv != self.header.version_id {
            self.is_latest = false;
            self.succ_mod_time = self.header.mod_time;
            return Ok(());
        }

        // We found what we need.
        self.found = true;
        let mut version = XlMetaV2Version::default();
        version.unmarshal_v(self.meta_v, metadata)?;
        self.fi = version.to_file_info(request.volume, request.path, request.all_parts)?;
        self.fi.is_latest = self.is_latest;
        if self.succ_mod_time != 0 {
            self.fi.successor_mod_time = time_unix_nano(self.succ_mod_time);
        }
        Ok(())
    }
}
