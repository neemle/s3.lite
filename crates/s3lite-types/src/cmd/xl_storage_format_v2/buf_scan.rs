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
use crate::cmd::xl_storage_format_v2::sys_meta::time_unix_nano;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version::XlMetaV2Version;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version_header::XlMetaV2VersionHeader;
use crate::cmd::xl_storage_format_v2::file_info_request::FileInfoRequest;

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
