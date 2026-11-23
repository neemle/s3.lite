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
use crate::cmd::xl_storage_format_v2::constants::{DELETE_TYPE, LEGACY_TYPE, OBJECT_TYPE, SIGNATURE_ERR, XL_FLAG_FREE_VERSION, XL_FLAG_INLINE_DATA, XL_FLAG_USES_DATA_DIR};
use crate::cmd::xl_storage_format_v2::sys_meta::{time_unix_nano, uuid_string};
use crate::cmd::xl_storage_format_v2::version_type::VersionType;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_delete_marker::XlMetaV2DeleteMarker;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_object::XlMetaV2Object;
use crate::cmd::xl_storage_format_v2::xl_flags::XlFlags;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version_header::XlMetaV2VersionHeader;

/// xlMetaV2Version describes the journal entry, Type defines
/// the current journal entry type other types might be nil based
/// on what Type field carries, it is imperative for the caller
/// to verify which journal type first before accessing rest of the fields.
#[derive(Clone, Debug, Default)]
pub struct XlMetaV2Version {
    pub type_: VersionType,
    pub object_v1: Option<Box<XlMetaV1Object>>, // msg "V1Obj"
    pub object_v2: Option<Box<XlMetaV2Object>>, // msg "V2Obj"
    pub delete_marker: Option<Box<XlMetaV2DeleteMarker>>, // msg "DelObj"
    pub written_by_version: u64, // Tracks written by s3.lite version (msg "v")
}

impl XlMetaV2Version {
pub fn get_data_dir(&self) -> String {
        let j = self;
        if j.valid() {
            if j.type_ == LEGACY_TYPE {
                return j.object_v1.as_ref().unwrap().data_dir.clone();
            } else if j.type_ == OBJECT_TYPE {
                return uuid_string(j.object_v2.as_ref().unwrap().data_dir);
            }
        }
        String::new()
    }

/// Valid xl meta xlMetaV2Version is valid
    pub fn valid(&self) -> bool {
        match self.type_ {
            LEGACY_TYPE => self.object_v1.as_ref().is_some_and(|object| object.valid()),
            OBJECT_TYPE => self.object_v2.as_ref().is_some_and(|object| {
                object.erasure_algorithm.valid()
                    && object.bitrot_checksum_algo.valid()
                    && is_xl_meta_erasure_info_valid(object.erasure_m, object.erasure_n)
                    && object.mod_time > 0
            }),
            DELETE_TYPE => self.delete_marker.as_ref().is_some_and(|marker| marker.mod_time > 0),
            _ => false,
        }
    }

/// header will return a shallow header of the version.
    pub fn header(&self) -> XlMetaV2VersionHeader {
        let j = self;
        let mut flags = XlFlags(0);
        if j.free_version() {
            flags |= XL_FLAG_FREE_VERSION;
        }
        // The signature below needs the object of an object version as well: one without it is no version to index.
        let object = if j.type_ == OBJECT_TYPE { Some(j.object_v2.as_ref().unwrap()) } else { None };
        if object.is_some_and(|object| object.uses_data_dir()) {
            flags |= XL_FLAG_USES_DATA_DIR;
        }
        if object.is_some_and(|object| object.inline_data()) {
            flags |= XL_FLAG_INLINE_DATA;
        }
        let (ec_m, ec_n) = object.map_or((0, 0), |object| (object.erasure_m as u8, object.erasure_n as u8));
        XlMetaV2VersionHeader {
            version_id: j.get_version_id(),
            mod_time: j.get_mod_time().unix_nanos(),
            signature: j.get_signature(),
            type_: j.type_,
            flags: flags,
            ec_n: ec_n,
            ec_m: ec_m,
        }
    }
}

impl XlMetaV2Version {
/// getSignature will return a signature that is expected to be the same across all disks.
    pub(crate) fn get_signature(&self) -> [u8; 4] {
        let j = self;
        if j.type_ == OBJECT_TYPE {
            return j.object_v2.as_ref().unwrap().signature();
        } else if j.type_ == DELETE_TYPE {
            return j.delete_marker.as_ref().unwrap().signature();
        } else if j.type_ == LEGACY_TYPE {
            return j.object_v1.as_ref().unwrap().signature();
        }
        SIGNATURE_ERR
    }

/// getModTime will return the ModTime of the underlying version.
    pub(crate) fn get_mod_time(&self) -> Timestamp {
        let j = self;
        if j.type_ == OBJECT_TYPE {
            return time_unix_nano(j.object_v2.as_ref().unwrap().mod_time);
        } else if j.type_ == DELETE_TYPE {
            return time_unix_nano(j.delete_marker.as_ref().unwrap().mod_time);
        } else if j.type_ == LEGACY_TYPE {
            return j.object_v1.as_ref().unwrap().stat.mod_time.clone();
        }
        Timestamp::default()
    }

/// getVersionID will return the versionID of the underlying version.
    pub(crate) fn get_version_id(&self) -> [u8; 16] {
        let j = self;
        if j.type_ == OBJECT_TYPE {
            return j.object_v2.as_ref().unwrap().version_id;
        } else if j.type_ == DELETE_TYPE {
            return j.delete_marker.as_ref().unwrap().version_id;
        } else if j.type_ == LEGACY_TYPE {
            return [0u8; 16];
        }
        [0u8; 16]
    }

/// ToFileInfo returns FileInfo of the underlying type.
    pub fn to_file_info(&self, volume: &str, path: &str, all_parts: bool) -> Result<FileInfo> {
        match self.type_ {
            OBJECT_TYPE | DELETE_TYPE => {}
            LEGACY_TYPE if self.object_v1.as_ref().unwrap().valid() => {}
            LEGACY_TYPE => return Err(StorageError::FileCorrupt.into()),
            _ => return Err(StorageError::FileNotFound.into()),
        }
        Ok(self.file_info(volume, path, all_parts))
    }

/// The FileInfo of a version of a known type; a legacy object must be valid.
    pub(crate) fn file_info(&self, volume: &str, path: &str, all_parts: bool) -> FileInfo {
        let j = self;
        let mut file_info = if j.type_ == OBJECT_TYPE {
            j.object_v2.as_ref().unwrap().to_file_info(volume, path, all_parts)
        } else if j.type_ == DELETE_TYPE {
            j.delete_marker.as_ref().unwrap().to_file_info(volume, path)
        } else {
            j.object_v1.as_ref().unwrap().file_info(volume, path)
        };
        file_info.written_by_version = j.written_by_version;
        file_info
    }
}
