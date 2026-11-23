use s3lite_time::Timestamp;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{CHECK_PART_SUCCESS, CheckPartsResp, FileInfo};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use chrono::{DateTime, Utc};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::{BitrotStreamSpec, bitrot_verify, conv_part_err_to_int};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::cmd::erasure_healing_common::common_list::erasure_distribution_reliable;

// Whether the metadata of one disk is outdated or its erasure distribution is broken.
fn meta_is_corrupted(meta: &FileInfo, latest_meta: &FileInfo, filter_by_e_tag: bool, ndisks: usize, distribution_reliable: bool) -> bool {
    let outdated = if filter_by_e_tag {
        meta.metadata.get("etag") != latest_meta.metadata.get("etag")
    } else {
        meta.mod_time != latest_meta.mod_time || meta.data_dir != latest_meta.data_dir
    };
    // a copy with another number of parts cannot be audited part by part against the latest one
    if outdated || meta.parts.len() != latest_meta.parts.len() {
        return true;
    }
    // Erasure distribution is not the same as onlineDisks: attempt a fix if possible, assuming other entries
    // might have the right erasure distribution.
    distribution_reliable && (!meta.is_valid() || (!meta.deleted && meta.erasure.distribution.len() != ndisks))
}

// The metadata error of every disk: the disks that failed, are offline or carry corrupt metadata are dropped from
// `onlineDisks` (and their metadata reset).
pub(super) fn drop_corrupt_metas(online_disks: &mut [Option<Arc<dyn StorageAPI>>], parts_metadata: &mut [FileInfo], errs: &[Option<Error>], latest_meta: &FileInfo, filter_by_e_tag: bool) -> Vec<Option<Error>> {
    let distribution_reliable = erasure_distribution_reliable(parts_metadata, online_disks.len());

    let mut meta_errs: Vec<Option<Error>> = (0..errs.len()).map(|_| None).collect();

    for i in 0..online_disks.len() {
        if let Some(err) = &errs[i] {
            meta_errs[i] = Some(anyhow!(err.to_string()));
            continue;
        }
        if online_disks[i].is_none() {
            // OfflineDisk
            meta_errs[i] = Some(StorageError::DiskNotFound.into());
            continue;
        }

        if meta_is_corrupted(&parts_metadata[i], latest_meta, filter_by_e_tag, online_disks.len(), distribution_reliable) {
            meta_errs[i] = Some(StorageError::FileCorrupt.into());
            parts_metadata[i] = FileInfo::default();
            online_disks[i] = None;
        }
    }
    meta_errs
}

// The state of the part stored inline in xl.meta.
pub(super) async fn verify_inline_data(metadata: &FileInfo, meta_data: &[u8]) -> i32 {
    let checksum_info = metadata.erasure.get_checksum_info(metadata.parts[0].number as i64);
    let mut reader = std::io::Cursor::new(meta_data);
    let spec = BitrotStreamSpec {
        want_size: meta_data.len() as i64,
        part_size: metadata.erasure.shard_file_size(metadata.size),
        shard_size: metadata.erasure.shard_size(),
        algo: checksum_info.algorithm,
    };
    let verify_err = bitrot_verify(&mut reader, spec, &checksum_info.hash).await;
    conv_part_err_to_int(verify_err.as_ref().err())
}
