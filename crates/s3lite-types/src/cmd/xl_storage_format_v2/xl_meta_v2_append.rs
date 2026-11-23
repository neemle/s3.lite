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
use crate::cmd::xl_storage_format_v2::constants::{XL_HEADER, XL_HEADER_VERSION, XL_META_VERSION, XL_VERSION_CURRENT};
use crate::cmd::xl_storage_format_v2::sys_meta::{append_meta_crc, meta_data_pool_get, meta_data_pool_put};
use crate::cmd::xl_storage_format_v2::xl_meta_v2::XlMetaV2;

impl XlMetaV2 {
/// AppendTo will marshal the data in z and append it to the provided slice.
    pub fn append_to(&self, destination: Vec<u8>) -> Result<Vec<u8>> {
        let x = self;
        let mut destination = destination;
        let size = x.append_size_hint(destination.len());
        if destination.capacity() < size {
            let mut buffer = Vec::with_capacity(size);
            buffer.extend_from_slice(&destination);
            destination = buffer;
        }
        x.data.validate()?;

        destination.extend_from_slice(&XL_HEADER[..]);
        destination.extend_from_slice(&XL_VERSION_CURRENT[..]);
        // Add "bin 32" type header to always have enough space.
        // We will fill out the correct size when we know it.
        destination.extend_from_slice(&[0xc6, 0, 0, 0, 0]);
        let data_offset = destination.len();

        destination = msgp::append_uint(destination, XL_HEADER_VERSION as u64);
        destination = msgp::append_uint(destination, XL_META_VERSION as u64);
        destination = msgp::append_int(destination, x.versions.len() as i64);

        let mut temporary = meta_data_pool_get();
        for ver in x.versions.iter() {
            // Add header
            temporary.clear();
            temporary = ver.header.encode_msg(temporary);
            destination = msgp::append_bytes(destination, &temporary);

            // Add full meta
            destination = msgp::append_bytes(destination, &ver.meta);
        }
        meta_data_pool_put(temporary); // defer metaDataPoolPut(tmp)

        // Update size...
        let length = (destination.len() - data_offset) as u32;
        destination[data_offset - 4..data_offset].copy_from_slice(&length.to_be_bytes());

        append_meta_crc(&mut destination, data_offset);
        destination.extend_from_slice(&x.data);
        Ok(destination)
    }

/// The size AppendTo needs when appending to a buffer that holds `dstLen` bytes already.
    pub(super) fn append_size_hint(&self, dst_len: usize) -> usize {
        // Header...
        let mut size = XL_HEADER.len() + XL_VERSION_CURRENT.len() + msgp::ARRAY_HEADER_SIZE + dst_len + 3 * msgp::UINT32_SIZE;
        // Existing + Inline data
        size += dst_len + self.data.len();
        // Versions...
        for ver in self.versions.iter() {
            size += 32 + ver.meta.len();
        }
        size
    }
}
