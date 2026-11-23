use s3lite_types::cmd::{
    DeleteOptions, FileInfo, InsufficientReadQuorum, ObjectPartInfo, RQErrType,
    RQ_INCONSISTENT_META, RQ_INSUFFICIENT_ONLINE_DRIVES,
};
use s3lite_time::Timestamp;
use crate::cmd::erasure_healing_common::TIME_SENTINEL;
use crate::cmd::erasure_metadata_utils::{
    OBJECT_OP_IGNORED_ERRS, eval_disks, reduce_read_quorum_errs, reduce_write_quorum_errs,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use sha2::{Digest, Sha256};
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::internal::crypto;
use crate::cmd::erasure_metadata::obj_props::ObjProps;
use crate::cmd::erasure_metadata::meta_target::MetaTarget;
use crate::cmd::erasure_metadata::meta_writer::MetaWriter;

// objectPartIndex - returns the index of matching object part number.
// Returns -1 if the part cannot be found.
pub fn object_part_index(parts: &[ObjectPartInfo], part_number: i64) -> i64 {
    for (i, part) in parts.iter().enumerate() {
        if part_number == part.number as i64 {
            return i as i64;
        }
    }
    -1
}

// objectPartIndexNums returns the index of the specified part number.
// Returns -1 if the part cannot be found.
pub fn object_part_index_nums(parts: &[i64], part_number: i64) -> i64 {
    for (i, part) in parts.iter().enumerate() {
        if *part != 0 && part_number == *part {
            return i as i64;
        }
    }
    -1
}

pub(crate) fn find_file_info_in_quorum(_ctx: &Ctx, meta_arr: &[FileInfo], mod_time: &Timestamp, etag: &str, quorum: i64) -> Result<FileInfo> {
    // with less quorum return error.
    if quorum < 1 {
        return Err(read_quorum_error(RQ_INSUFFICIENT_ONLINE_DRIVES));
    }
    let meta_hashes = meta_hashes_of(meta_arr, mod_time, etag);

    // How many FileInfos carry each hash, and the position of the first one.
    let mut meta_hash_count_map: HashMap<&str, (i64, usize)> = HashMap::new();
    for (position, hash) in meta_hashes.iter().enumerate().filter(|(_, hash)| !hash.is_empty()) {
        meta_hash_count_map.entry(hash).or_insert((0, position)).0 += 1;
    }

    let (max_hash, first_position) = meta_hash_count_map
        .iter()
        .max_by_key(|(_, (count, _))| *count)
        .filter(|(_, (count, _))| *count >= quorum)
        .map(|(hash, (_, position))| (*hash, *position))
        .ok_or_else(|| read_quorum_error(RQ_INCONSISTENT_META))?;

    Ok(with_props_in_quorum(meta_arr[first_position].clone(), meta_arr, &meta_hashes, max_hash, quorum))
}

fn read_quorum_error(type_: RQErrType) -> anyhow::Error {
    InsufficientReadQuorum { err: Some(anyhow::Error::new(ErasureError::ReadQuorum).into()), type_, ..Default::default() }.into()
}

// The hash of the fields of every valid FileInfo that must agree in quorum ("" for the ones that do not match the
// wanted modTime or etag).
fn meta_hashes_of(meta_arr: &[FileInfo], mod_time: &Timestamp, etag: &str) -> Vec<String> {
    let mut meta_hashes: Vec<String> = vec![String::new(); meta_arr.len()];
    let mut hasher = Sha256::new(); // sha256.New()
    for (i, meta) in meta_arr.iter().enumerate() {
        if !meta.is_valid() {
            continue;
        }
        let etag_only = *mod_time == *TIME_SENTINEL && (etag != "" && Some(&etag.to_string()) == meta.metadata.get("etag"));
        let mtime_valid = meta.mod_time == *mod_time;
        if mtime_valid || etag_only {
            hash_quorum_fields(&mut hasher, meta);
            meta_hashes[i] = hex::encode(hasher.finalize_reset());
        }
    }
    meta_hashes
}

// Feeds the fields of `meta` that have to match in quorum to the hash.
fn hash_quorum_fields(sha256: &mut Sha256, meta: &FileInfo) {
    sha256.update(format!("{}", meta.xlv1).as_bytes());
    for part in meta.parts.iter() {
        sha256.update(format!("part.{}", part.number).as_bytes());
        sha256.update(format!("part.{}", part.size).as_bytes());
    }
    // Previously we checked if we had quorum on DataDir value.
    // We have removed this check to allow reading objects with different DataDir
    // values in a few drives (due to a rebalance-stop race bug)
    // provided their their etags or ModTimes match.

    if !meta.deleted && meta.size != 0 {
        sha256.update(format!("{}+{}", meta.erasure.data_blocks, meta.erasure.parity_blocks).as_bytes());
        sha256.update(format!("[{}]", meta.erasure.distribution.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" ")).as_bytes());
    }

    if meta.is_remote() {
        // ILM transition fields
        sha256.update(meta.transition_status.to_string().as_bytes());
        sha256.update(meta.transition_tier.to_string().as_bytes());
        sha256.update(meta.transitioned_obj_name.to_string().as_bytes());
        sha256.update(meta.transition_version_id.to_string().as_bytes());
    }

    // If metadata says encrypted, ask for it in quorum.
    let (etyp, ok) = crypto::is_encrypted(&meta.metadata);
    if ok {
        sha256.update(etyp.map(s3lite_crypto::internal::crypto::Type::string).unwrap_or_default().as_bytes());
    }

    // If compressed, look for compressed FileInfo only
    if meta.is_compressed() {
        sha256.update(meta.metadata.get(&format!("{RESERVED_METADATA_PREFIX}compression")).cloned().unwrap_or_default().as_bytes());
    }
}

// The candidate FileInfo (the first one with the hash in quorum) with its successor mod time and numVersions updated
// with the values in quorum when available.
fn with_props_in_quorum(mut candidate: FileInfo, meta_arr: &[FileInfo], meta_hashes: &[String], max_hash: &str, quorum: i64) -> FileInfo {
    // Find the successor mod time and numVersions in quorum, otherwise leave the
    // candidate as found
    let mut other_props_map: HashMap<ObjProps, i64> = HashMap::new();
    for (meta, _) in meta_arr.iter().zip(meta_hashes).filter(|(_, hash)| *hash == max_hash) {
        let props = ObjProps { succ_mod_time: meta.successor_mod_time.clone(), num_versions: meta.num_versions as i64 };
        *other_props_map.entry(props).or_insert(0) += 1;
    }

    // Update candidate FileInfo with succModTime and numVersions in quorum when available
    let in_quorum = other_props_map.into_iter().filter(|(_, count)| *count >= quorum).max_by_key(|(_, count)| *count);
    if let Some((props, _)) = in_quorum {
        candidate.is_latest = props.succ_mod_time.is_zero();
        candidate.successor_mod_time = props.succ_mod_time;
        candidate.num_versions = props.num_versions as _;
    }
    candidate
}

// pickValidFileInfo - picks one valid FileInfo content and returns from a
// slice of FileInfo.
pub fn pick_valid_file_info(ctx: &Ctx, meta_arr: &[FileInfo], mod_time: Timestamp, etag: &str, quorum: i64) -> Result<FileInfo> {
    find_file_info_in_quorum(ctx, meta_arr, &mod_time, etag, quorum)
}

pub async fn write_all_metadata(ctx: &Ctx, disks: &[Option<Arc<dyn StorageAPI>>], target: MetaTarget<'_>, files: &[FileInfo]) -> (Vec<Option<Arc<dyn StorageAPI>>>, Option<Error>) {
    MetaWriter { ctx, disks, target }.write(files, true).await
}

// writeUniqueFileInfo - writes unique `xl.meta` content for each disk concurrently.
pub async fn write_unique_file_info(ctx: &Ctx, disks: &[Option<Arc<dyn StorageAPI>>], target: MetaTarget<'_>, files: &[FileInfo]) -> (Vec<Option<Arc<dyn StorageAPI>>>, Option<Error>) {
    MetaWriter { ctx, disks, target }.write(files, false).await
}

pub fn common_parity(parities: &[i64]) -> i64 {
    let modulus = parities.len() as i64;

    let mut occ_map: std::collections::BTreeMap<i64, i64> = std::collections::BTreeMap::new();
    for parity in parities {
        *occ_map.entry(*parity).or_insert(0) += 1;
    }

    let mut max_occ: i64 = 0;
    let mut cparity: i64 = 0;
    for (parity, occ) in occ_map.iter() {
        let (parity, occ) = (*parity, *occ);
        if parity == -1 {
            // Ignore non defined parity
            continue;
        }

        // parity == 0 implies that this object version is a delete marker
        let read_quorum = if parity == 0 { modulus / 2 + 1 } else { modulus - parity };
        if occ < read_quorum {
            // Ignore this parity since we don't have enough shards for read quorum
            continue;
        }

        if occ > max_occ {
            max_occ = occ;
            cparity = parity;
        }
    }

    if max_occ == 0 {
        // Did not found anything useful
        return -1;
    }
    cparity
}

pub fn list_object_parities(parts_metadata: &[FileInfo], errs: &[Option<Error>]) -> Vec<i64> {
    let total_shards = parts_metadata.len() as i64;
    let mut parities: Vec<i64> = vec![0; parts_metadata.len()];
    for (index, metadata) in parts_metadata.iter().enumerate() {
        if errs[index].is_some() {
            parities[index] = -1;
            continue;
        }
        if !metadata.is_valid() {
            parities[index] = -1;
            continue;
        }
        //nolint:gocritic
        // Delete marker or zero byte objects take highest parity.
        if metadata.deleted || metadata.size == 0 {
            parities[index] = total_shards / 2;
        } else if metadata.transition_status == lifecycle::TRANSITION_COMPLETE {
            // For tiered objects, read quorum is N/2+1 to ensure simple majority on xl.meta.
            // It is not equal to EcM because the data integrity is entrusted with the warm tier.
            // However, we never go below EcM, in case of a EcM=EcN setup.
            parities[index] = std::cmp::max(total_shards - (total_shards / 2 + 1), metadata.erasure.parity_blocks as i64);
        } else {
            parities[index] = metadata.erasure.parity_blocks as i64;
        }
    }
    parities
}

// Returns per object readQuorum and writeQuorum
// readQuorum is the min required disks to read data.
// writeQuorum is the min required disks to write data.
pub fn object_quorum_from_meta(ctx: &Ctx, parts_meta_data: &[FileInfo], errs: &mut [Option<Error>], default_parity_count: i64) -> Result<(i64, i64)> {
    // There should be at least half correct entries, if not return failure
    let mut expected_r_quorum = (parts_meta_data.len() / 2) as i64;
    if default_parity_count == 0 {
        // if parity count is '0', we expected all entries to be present.
        expected_r_quorum = parts_meta_data.len() as i64;
    }

    let reduced_err = reduce_read_quorum_errs(ctx, errs, &OBJECT_OP_IGNORED_ERRS, expected_r_quorum);
    if let Some(reduced_err) = reduced_err {
        return Err(reduced_err);
    }

    // special case when parity is '0'
    if default_parity_count == 0 {
        return Ok((parts_meta_data.len() as i64, parts_meta_data.len() as i64));
    }

    let parities = list_object_parities(parts_meta_data, errs);
    let parity_blocks = common_parity(&parities);
    if parity_blocks < 0 {
        return Err(InsufficientReadQuorum { err: Some(anyhow::Error::new(ErasureError::ReadQuorum).into()), type_: RQ_INSUFFICIENT_ONLINE_DRIVES, ..Default::default() }.into());
    }

    let data_blocks = parts_meta_data.len() as i64 - parity_blocks;

    let mut write_quorum = data_blocks;
    if data_blocks == parity_blocks {
        write_quorum += 1;
    }

    // Since all the valid erasure code meta updated at the same time are equivalent, pass dataBlocks
    // from latestFileInfo to get the quorum
    Ok((data_blocks, write_quorum))
}
