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

/// The state of readXLMetaNoData: what has been read of the xl.meta so far, and what may still be read.
pub(super) struct NoDataReader<'r> {
    pub(super) buf: Vec<u8>,
    pub(super) source: &'r mut dyn std::io::Read,
    pub(super) has_full: bool,
    pub(super) size: i64,
}

impl NoDataReader<'_> {
/// Makes sure at least n bytes are buffered.
    pub(super) fn read_more(&mut self, n: i64) -> Result<()> {
        let has = self.buf.len() as i64;
        if has >= n {
            return Ok(());
        }
        if self.has_full || n > self.size {
            return Err(anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::UnexpectedEof)));
        }
        self.buf.resize(n as usize, 0);
        if let Err(mut err) = self.source.read_exact(&mut self.buf[has as usize..]) {
            if err.kind() == std::io::ErrorKind::UnexpectedEof {
                // Returned if we read nothing.
                err = std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
            }
            return Err(anyhow!("readXLMetaNoData(readMore): {}", err));
        }
        Ok(())
    }

/// Reads the metadata (and its CRC from v1.2 on) and truncates the buffer right behind it, dropping the data.
    pub(super) fn truncate_after_meta(&mut self, tmp_off: usize, minor: u16) -> Result<()> {
        let (sz, tmp2) = msgp::read_bytes_header(&self.buf[tmp_off..])
            .map_err(|error| anyhow!("readXLMetaNoData(read_meta): unknown metadata version {}", error))?;
        let mut want = sz as i64 + (self.buf.len() - tmp2.len()) as i64;

        // v1.1 does not have CRC.
        if minor < 2 {
            self.read_more(want)?;
            self.buf.truncate(want as usize);
            return Ok(());
        }

        // CRC is variable length, so we need to truncate exactly that.
        let want_max = std::cmp::min(want + msgp::UINT32_SIZE as i64, self.size);
        self.read_more(want_max)?;

        if (self.buf.len() as i64) < want {
            let (len, error) = (self.buf.len(), StorageError::FileCorrupt);
            return Err(anyhow!("buffer shorter than expected (buflen: {}, want: {}): {}", len, want, error));
        }

        let temporary = &self.buf[want as usize..];
        let (_, after) = msgp::read_uint32_bytes(temporary)
            .map_err(|error| anyhow!("readXLMetaNoData(read_meta): unknown metadata version {}", error))?;
        want += (temporary.len() - after.len()) as i64;

        self.buf.truncate(want as usize);
        Ok(())
    }
}
