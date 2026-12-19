use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::FileInfo;
use crate::prelude::Error;
use std::sync::Arc;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::{BitrotStreamSpec, HIGHWAY_HASH256_S, bitrot_verify, conv_part_err_to_int};
use s3lite_types::cmd::{CHECK_PART_FILE_CORRUPT, CHECK_PART_SUCCESS};
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::{ScanDepth, ShardError, ShardGeometry, ShardSource, ShardState};
use s3lite_types::cmd::ErasureInfo;
use s3lite_v1_shards::V1Shards;
use crate::cmd::bitrot_streaming::shard_framing;
use anyhow::anyhow;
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

// A part stored inline behind streaming hashes is a shard file held in memory: the shard format verifies all of it.
fn inline_shard_holds(shard_size: i64, part_length: u64, data: &[u8]) -> bool {
    let framing = shard_framing(shard_size.max(1));
    framing.iter().any(|coder| matches!(coder.scan(part_length, ScanDepth::Deep, ShardSource::Memory(data)), Ok(ShardState::Sound)))
}

// The bytes of a part of `size` bytes in one shard file, hashes not counted, and the bytes of a shard of a full block,
// under the layout of the metadata; a layout or a size the shard format refuses is an error.
fn streamed_lengths(erasure: &ErasureInfo, size: i64) -> Result<(u64, i64), Box<dyn std::error::Error>> {
    let shards = |count: usize| u8::try_from(count).map_err(|_| ShardError::Invalid("more than 256 shards"));
    let coder = V1Shards.coder(ShardGeometry { data_shards: shards(erasure.data_blocks)?, parity_shards: shards(erasure.parity_blocks)?, block_size: erasure.block_size })?;
    let stored = u64::try_from(size)?;
    // A known length always has a length of shard bytes, and a shard of a full block is no longer than the block,
    // whose size is an i64.
    coder.data_length(Some(stored)).map(|data| (data.unwrap_or_default(), coder.shard_size() as i64)).map_err(Into::into)
}

// The state of the part stored inline in xl.meta.
pub(super) async fn verify_inline_data(metadata: &FileInfo, meta_data: &[u8]) -> i32 {
    let checksum_info = metadata.erasure.get_checksum_info(metadata.parts[0].number as i64);
    if checksum_info.algorithm == HIGHWAY_HASH256_S {
        let Ok((part_length, shard_size)) = streamed_lengths(&metadata.erasure, metadata.size) else {
            return CHECK_PART_FILE_CORRUPT;
        };
        let holds = inline_shard_holds(shard_size, part_length, meta_data);
        return if holds { CHECK_PART_SUCCESS } else { CHECK_PART_FILE_CORRUPT };
    }
    // a legacy whole-file digest, which is over the bytes as they are and takes no shard lengths
    let mut reader = std::io::Cursor::new(meta_data);
    let spec = BitrotStreamSpec { want_size: meta_data.len() as i64, part_size: 0, shard_size: 0, algo: checksum_info.algorithm };
    let verify_err = bitrot_verify(&mut reader, spec, &checksum_info.hash).await;
    conv_part_err_to_int(verify_err.as_ref().err())
}

#[cfg(test)]
mod metadata_policy_tests;
