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
use crate::cmd::xl_storage_format_v2::constants::{DELETE_TYPE, EMPTY_UUID, LEGACY_TYPE, META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, OBJECT_TYPE};
use crate::cmd::xl_storage_format_v2::sys_meta::{sys_string, uuid_string};
use crate::cmd::xl_storage_format_v2::bytes_version::{delete_target_bytes, inline_data_key, needs_version_update, set_delete_marker_replication_meta};
use crate::cmd::xl_storage_format_v2::xl_meta_v2_delete_marker::XlMetaV2DeleteMarker;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version::XlMetaV2Version;
use crate::cmd::xl_storage_format_v2::xl_meta_v2::XlMetaV2;
use crate::cmd::xl_storage_format_v2::delete_version_ctx::DeleteVersionCtx;

impl XlMetaV2 {
/// setIdx will replace a version at a given index.
    /// Note that versions may become re-sorted if modtime changes.
    #[cfg(test)]
    pub(crate) fn set_idx(&mut self, index: isize, ver: XlMetaV2Version) -> Result<()> {
        let x = self;
        if index < 0 || index as usize >= x.versions.len() {
            return Err(StorageError::FileNotFound.into());
        }
        x.replace_version(index as usize, ver);
        Ok(())
    }

pub fn find_version_str(&self, key: &str) -> Result<(isize, XlMetaV2Version)> {
        let x = self;
        let mut key = key;
        if key == NULL_VERSION_ID {
            key = "";
        }
        let mut uuid_bytes = [0u8; 16];
        if key != "" {
            match uuid::Uuid::parse_str(key) {
                Ok(uuid) => uuid_bytes = *uuid.as_bytes(),
                Err(_) => return Err(StorageError::FileVersionNotFound.into()),
            }
        }
        x.find_version(uuid_bytes)
    }

pub(crate) fn find_version(&self, key: [u8; 16]) -> Result<(isize, XlMetaV2Version)> {
        let x = self;
        for (i, ver) in x.versions.iter().enumerate() {
            if key == ver.header.version_id {
                let object = x.get_idx(i as isize)?;
                return Ok((i as isize, object));
            }
        }
        Err(StorageError::FileVersionNotFound.into())
    }

pub(crate) fn get_idx(&self, index: isize) -> Result<XlMetaV2Version> {
        let x = self;
        if index < 0 || index as usize >= x.versions.len() {
            return Err(StorageError::FileNotFound.into());
        }
        let mut destination = XlMetaV2Version::default();
        destination.unmarshal_v(x.meta_v, &x.versions[index as usize].meta)?;
        Ok(destination)
    }

/// Replaces the version at an index that is there.
    /// Note that versions may become re-sorted if modtime changes.
    pub(crate) fn replace_version(&mut self, index: usize, ver: XlMetaV2Version) {
        let x = self;
        let ver = ver.for_storage(x.settings.meta_prefix);
        let prev_mod = x.versions[index].header.mod_time;
        let mut prev_meta = std::mem::take(&mut x.versions[index].meta);
        prev_meta.clear();
        x.versions[index].meta = ver.encode_msg(prev_meta);
        x.versions[index].header = ver.header();
        if prev_mod != x.versions[index].header.mod_time {
            x.sort_by_mod_time();
        }
    }

/// getDataDirs will return all data directories in the metadata
    /// as well as all version ids used for inline data.
    pub fn get_data_dirs(&self) -> Result<Vec<String>> {
        let x = self;
        let mut dds: Vec<String> = Vec::with_capacity(x.versions.len() * 2);
        for (i, ver) in x.versions.iter().enumerate() {
            if ver.header.type_ == DELETE_TYPE {
                continue;
            }

            let object = x.get_idx(i as isize)?;
            if ver.header.type_ == OBJECT_TYPE {
                let o2 = object.object_v2.as_ref().ok_or_else(|| anyhow!("obj.ObjectV2 unexpectedly nil"))?;
                dds.push(uuid_string(o2.data_dir));
                dds.push(inline_data_key(o2.version_id));
            } else if ver.header.type_ == LEGACY_TYPE {
                let o1 = object.object_v1.as_ref().ok_or_else(|| anyhow!("obj.ObjectV1 unexpectedly nil"))?;
                dds.push(o1.data_dir.clone());
            }
        }
        Ok(dds)
    }

/// sortByModTime will sort versions by modtime in descending order,
    /// meaning index 0 will be latest version.
    pub(crate) fn sort_by_mod_time(&mut self) {
        let x = self;
        // Quick check
        if x.versions.len() <= 1 || x.versions.windows(2).all(|w| !w[1].header.sorts_before(w[0].header)) {
            return;
        }

        // We should sort.
        x.versions.sort_by(|left, right| right.header.sorts_before(left.header).cmp(&left.header.sorts_before(right.header)));
    }

/// DeleteVersion deletes the version specified by version id.
    /// returns to the caller which dataDir to delete, also
    /// indicates if this is the last version.
    pub fn delete_version(&mut self, file_info: FileInfo) -> Result<String> {
        let x = self;
        let mut file_info = file_info;
        let uv = delete_target_bytes(&mut file_info)?;

        if file_info.tier_free_version() {
            x.check_tier_free_version(uv, &file_info)?;
        }
        if file_info.expire_restored {
            return x.expire_restored_cache(uv);
        }

        let ventry = x.delete_marker_entry(uv, &file_info)?;
        let ctx = DeleteVersionCtx { update_version: needs_version_update(&file_info), fi: &file_info, uv, ventry };
        if let Some(data_dir) = x.delete_matching_version(&ctx)? {
            return Ok(data_dir);
        }
        if let Some(data_dir) = x.delete_tiered_object_version(&ctx)? {
            return Ok(data_dir);
        }

        if file_info.deleted {
            x.insert_version(ctx.ventry)?;
            return Ok(String::new());
        }
        Err(StorageError::FileVersionNotFound.into())
    }

/// A free-version to delete must be a free-version of the tier object that fi describes.
    pub(super) fn check_tier_free_version(&self, uv: [u8; 16], file_info: &FileInfo) -> Result<()> {
        let (_, ver) = self.find_version(uv)?;
        let marker = ver.delete_marker.as_ref();
        let is_free_version = ver.type_ == DELETE_TYPE && marker.unwrap().free_version();
        if !is_free_version {
            return Err(StorageError::FileVersionNotFound.into());
        }
        let sys = &marker.unwrap().meta_sys;
        if sys_string(sys, META_TIER_NAME.as_str()) != file_info.transition_tier
            || sys_string(sys, META_TIER_OBJ_NAME.as_str()) != file_info.transitioned_obj_name
            || sys_string(sys, META_TIER_VERSION_ID.as_str()) != file_info.transition_version_id
        {
            return Err(StorageError::FileVersionNotFound.into());
        }
        Ok(())
    }

/// Removes the restored copy of a tiered object; returns the data directory to delete, if any.
    pub(super) fn expire_restored_cache(&mut self, uv: [u8; 16]) -> Result<String> {
        let (i, mut ver) = self.find_version(uv)?;
        // Check the stored type and transition before any marker, legacy or
        // replication mutation. Only completed tiered objects own a cache.
        if ver.type_ != OBJECT_TYPE
            || sys_string(&ver.object_v2.as_ref().unwrap().meta_sys, META_TIER_STATUS.as_str()) != lifecycle::TRANSITION_COMPLETE
        {
            return Ok(String::new());
        }
        ver.object_v2.as_mut().unwrap().remove_restore_hdrs();
        self.replace_version(i as usize, ver.clone());
        let o2 = ver.object_v2.as_ref().unwrap();
        if self.shared_data_dir_count(o2.version_id, o2.data_dir) > 0 {
            return Ok(String::new());
        }
        Ok(uuid_string(o2.data_dir))
    }

/// The delete marker to add for fi: empty unless fi is a delete.
    pub(super) fn delete_marker_entry(&self, uv: [u8; 16], file_info: &FileInfo) -> Result<XlMetaV2Version> {
        if !file_info.deleted {
            return Ok(XlMetaV2Version::default());
        }
        let mut ventry = XlMetaV2Version {
            type_: DELETE_TYPE,
            delete_marker: Some(Box::new(XlMetaV2DeleteMarker {
                version_id: uv,
                mod_time: file_info.mod_time.unix_nanos(),
                meta_sys: msgp::Nilable::make(),
            })),
            written_by_version: self.settings.version_unix,
            ..Default::default()
        };
        if !ventry.valid() {
            return Err(anyhow!("internal error: invalid version entry generated"));
        }
        set_delete_marker_replication_meta(ventry.delete_marker.as_mut().unwrap(), file_info);
        Ok(ventry)
    }

/// Deletes (or updates, for a replication state change) the first version that has the id and a type that
    /// the delete applies to. Returns the data directory to delete, None when no such version was found.
    pub(super) fn delete_matching_version(&mut self, ctx: &DeleteVersionCtx) -> Result<Option<String>> {
        for i in 0..self.versions.len() {
            if self.versions[i].header.version_id != ctx.uv {
                continue;
            }
            let htype = self.versions[i].header.type_;
            if htype == LEGACY_TYPE {
                return self.delete_legacy_version(i, ctx).map(Some);
            } else if htype == DELETE_TYPE {
                return self.update_or_remove_delete_marker(i, ctx).map(Some);
            } else if htype == OBJECT_TYPE && ctx.update_version && !ctx.fi.deleted {
                return self.record_object_purge_status(i, ctx).map(Some);
            }
        }
        Ok(None)
    }

pub(super) fn delete_legacy_version(&mut self, i: usize, ctx: &DeleteVersionCtx) -> Result<String> {
        let ver = self.get_idx(i as isize)?;
        self.versions.remove(i);
        let mut error: Result<()> = Ok(());
        if ctx.fi.deleted {
            error = self.insert_version(ctx.ventry.clone());
        }
        let dd = ver.object_v1.as_ref().unwrap().data_dir.clone();
        error?;
        Ok(dd)
    }

pub(super) fn update_or_remove_delete_marker(&mut self, i: usize, ctx: &DeleteVersionCtx) -> Result<String> {
        let file_info = ctx.fi;
        if ctx.update_version {
            let mut ver = self.get_idx(i as isize)?;
            let dm = ver.delete_marker.as_mut().unwrap();
            if dm.meta_sys.len() == 0 {
                dm.meta_sys = msgp::Nilable::make();
            }
            set_delete_marker_replication_meta(dm, file_info);
            self.replace_version(i, ver);
            return Ok(String::new());
        }
        self.versions.remove(i);
        let purge_not_complete = file_info.version_purge_status().empty() || file_info.version_purge_status() != *replication::VERSION_PURGE_COMPLETE;
        if file_info.mark_deleted && purge_not_complete {
            self.insert_version(ctx.ventry.clone())?;
        } else if file_info.deleted && uuid_string(ctx.uv) == EMPTY_UUID {
            self.insert_version(ctx.ventry.clone())?;
        }
        Ok(String::new())
    }
}
