use s3lite_msgp as msgp;
use crate::prelude::Result;
use crate::internal::bucket::lifecycle;
use crate::reloc::erasure::VERSION_PURGE_STATUS_KEY;
use crate::cmd::xl_storage_format_v2::OBJECT_TYPE;
use crate::cmd::xl_storage_format_v2::sys_meta::uuid_string;
use crate::cmd::xl_storage_format_v2::XlMetaV2;
use crate::cmd::xl_storage_format_v2::delete_version_ctx::DeleteVersionCtx;

impl XlMetaV2 {
pub(super) fn record_object_purge_status(&mut self, i: usize, ctx: &DeleteVersionCtx) -> Result<String> {
        let file_info = ctx.fi;
        let mut ver = self.get_idx(i as isize)?;
        let o2 = ver.object_v2.as_mut().unwrap();
        let purge_status = file_info.replication_state.version_purge_status_internal.clone();
        o2.meta_sys.insert(VERSION_PURGE_STATUS_KEY.to_string(), purge_status.into_bytes());
        for (k, value) in file_info.replication_state.reset_statuses_map.iter() {
            o2.meta_sys.insert(k.clone(), msgp::wire_string_to_bytes(value).into_owned());
        }
        let dd = uuid_string(o2.data_dir);
        self.replace_version(i, ver);
        Ok(dd)
    }

/// Removes the first object version that has the id (or transitions it, for a completed transition), and
    /// adds the free-version of its tiered content. Returns the data directory to delete, None when not found.
    pub(super) fn delete_tiered_object_version(&mut self, ctx: &DeleteVersionCtx) -> Result<Option<String>> {
        for i in 0..self.versions.len() {
            if self.versions[i].header.type_ != OBJECT_TYPE || self.versions[i].header.version_id != ctx.uv {
                continue;
            }
            return self.remove_or_transition_object(i, ctx).map(Some);
        }
        Ok(None)
    }

pub(super) fn remove_or_transition_object(&mut self, i: usize, ctx: &DeleteVersionCtx) -> Result<String> {
        let file_info = ctx.fi;
        let mut ver = self.get_idx(i as isize)?;
        let mut error: Result<()> = Ok(());
        if file_info.transition_status == lifecycle::TRANSITION_COMPLETE {
            ver.object_v2.as_mut().unwrap().set_transition(file_info);
            ver.object_v2.as_mut().unwrap().reset_inline_data();
            self.replace_version(i, ver.clone());
        } else {
            self.versions.remove(i);
            // if uv has tiered content we add a
            // free-version to track it for
            // asynchronous deletion via scanner.
            let o2 = ver.object_v2.as_ref().unwrap();
            let (free_ver, to_free) = o2.init_free_version(file_info.clone(), self.settings.version_unix);
            if to_free {
                error = self.insert_version(free_ver);
            }
        }

        if file_info.deleted {
            error = self.insert_version(ctx.ventry.clone());
        }
        let o2 = ver.object_v2.as_ref().unwrap();
        if self.shared_data_dir_count(o2.version_id, o2.data_dir) > 0 {
            // Found that another version references the same dataDir
            // we shouldn't remove it, and only remove the version instead
            return Ok(String::new());
        }
        error?;
        Ok(uuid_string(o2.data_dir))
    }
}
