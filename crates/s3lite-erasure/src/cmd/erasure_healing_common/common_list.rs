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
use crate::cmd::erasure_healing_common::meta_corrupted::drop_corrupt_metas;
use crate::cmd::erasure_healing_common::constants::TIME_SENTINEL;
use crate::cmd::erasure_healing_common::parts_audit::PartsAudit;
use crate::cmd::erasure_healing_common::parts_check::PartsCheck;

// The most frequent non-empty etag and how many times it occurs; the first one seen wins a tie.
fn common_e_tags(etags: &[String]) -> (String, i64) {
    let mut occurrences: Vec<(&String, i64)> = Vec::with_capacity(etags.len());

    // Ignore the uuid sentinel and count the rest.
    for etag in etags.iter().filter(|etag| !etag.is_empty()) {
        match occurrences.iter_mut().find(|entry| entry.0 == etag) {
            Some(entry) => entry.1 += 1,
            None => occurrences.push((etag, 1)),
        }
    }

    // The most frequent one; the first seen wins a tie.
    occurrences.into_iter().rev().max_by_key(|(_, count)| *count).map_or((String::new(), 0), |(etag, count)| (etag.clone(), count))
}

// commonTime returns a maximally occurring time from a list of time if it
// occurs >= quorum, else return timeSentinel (the latest of equally frequent times wins)
pub fn common_time(mod_times: &[Timestamp], quorum: i64) -> Timestamp {
    let mut time_occurrence_map: HashMap<i64, i64> = HashMap::with_capacity(mod_times.len());
    // Ignore the uuid sentinel and count the rest.
    for time in mod_times.iter().filter(|time| **time != *TIME_SENTINEL && !time.is_zero()) {
        *time_occurrence_map.entry(time.timestamp_nanos_opt().unwrap_or(0)).or_insert(0) += 1;
    }

    // The most frequent one, the latest of equally frequent ones.
    let (latest, maxima) = time_occurrence_map.into_iter().max_by_key(|&(nano, count)| (count, nano)).unwrap_or((0, 0));
    if maxima >= quorum {
        return Timestamp(DateTime::<Utc>::from_timestamp_nanos(latest));
    }

    TIME_SENTINEL.clone()
}

pub fn common_e_tag(etags: &[String], quorum: i64) -> String {
    let (etag, count) = common_e_tags(etags);
    if count >= quorum {
        return etag;
    }
    String::new()
}

// Boot modTimes up to disk count, setting the value to time sentinel.
fn boot_modtimes(disk_count: usize) -> Vec<Timestamp> {
    vec![TIME_SENTINEL.clone(); disk_count]
}

pub(crate) fn list_object_e_tags(parts_metadata: &[FileInfo], errs: &[Option<Error>], quorum: i64) -> Vec<String> {
    let mut etags: Vec<String> = vec![String::new(); parts_metadata.len()];
    let mut vid_map: HashMap<String, i64> = HashMap::new();
    for (index, metadata) in parts_metadata.iter().enumerate() {
        if errs[index].is_some() {
            continue;
        }
        let mut vid = metadata.version_id.clone();
        if metadata.version_id == "" {
            vid = NULL_VERSION_ID.to_string();
        }
        *vid_map.entry(vid).or_insert(0) += 1;
        etags[index] = metadata.metadata.get("etag").cloned().unwrap_or_default();
    }

    for (_, count) in vid_map.iter() {
        // do we have enough common versions
        // that have enough quorum to satisfy
        // the etag.
        if *count >= quorum {
            return etags;
        }
    }

    vec![String::new(); parts_metadata.len()]
}

// Extracts list of times from FileInfo slice and returns, skips
// slice elements which have errors.
pub(crate) fn list_object_modtimes(parts_metadata: &[FileInfo], errs: &[Option<Error>]) -> Vec<Timestamp> {
    let mut mod_times = boot_modtimes(parts_metadata.len());
    for (index, metadata) in parts_metadata.iter().enumerate() {
        if errs[index].is_some() {
            continue;
        }
        // Once the file is found, save the uuid saved on disk.
        mod_times[index] = metadata.mod_time.clone();
    }
    mod_times
}

pub fn filter_online_disks_inplace(file_info: &FileInfo, parts_metadata: &[FileInfo], online_disks: &mut [Option<Arc<dyn StorageAPI>>]) {
    for (i, metadata) in parts_metadata.iter().enumerate() {
        if file_info.xlv1 == metadata.xlv1 {
            continue;
        }
        online_disks[i] = None;
    }
}

// Notes:
// There are 5 possible states a disk could be in,
// 1. __online__             - has the latest copy of xl.meta - returned by listOnlineDisks
//
// 2. __offline__            - err == StorageError::DiskNotFound
//
// 3. __availableWithParts__ - has the latest copy of xl.meta and has all
//                             parts with checksums matching; returned by disksWithAllParts
//
// 4. __outdated__           - returned by outDatedDisk, provided []StorageAPI
//                             returned by diskWithAllParts is passed for latestDisks.
//    - has an old copy of xl.meta
//    - doesn't have xl.meta (StorageError::FileNotFound)
//    - has the latest xl.meta but one or more parts are corrupt
//
// 5. __missingParts__       - has the latest copy of xl.meta but has some parts
// missing.  This is identified separately since this may need manual
// inspection to understand the root cause. E.g, this could be due to
// backend filesystem corruption.

// listOnlineDisks - returns
// - a slice of disks where disk having 'older' xl.meta (or nothing)
// are set to nil.
// - latest (in time) of the maximally occurring modTime(s), which has at least quorum occurrences.
pub fn list_online_disks(disks: &[Option<Arc<dyn StorageAPI>>], parts_metadata: &[FileInfo], errs: &[Option<Error>], quorum: i64) -> (Vec<Option<Arc<dyn StorageAPI>>>, Timestamp, String) {
    let mut online_disks: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; disks.len()];

    // List all the file commit ids from parts metadata.
    let mod_times = list_object_modtimes(parts_metadata, errs);

    // Reduce list of UUIDs to a single common value.
    let mod_time = common_time(&mod_times, quorum);

    if mod_time == *TIME_SENTINEL {
        let etags = list_object_e_tags(parts_metadata, errs, quorum);

        let etag = common_e_tag(&etags, quorum);

        if etag != "" {
            // allow this fallback only if a non-empty etag is found.
            pick_online_disks(&mut online_disks, disks, parts_metadata, etags.iter().map(|candidate| *candidate == etag));
            return (online_disks, mod_time, etag);
        }
    }

    // Create a new online disks slice, which have common uuid.
    pick_online_disks(&mut online_disks, disks, parts_metadata, mod_times.iter().map(|candidate| *candidate == mod_time));

    (online_disks, mod_time, String::new())
}

// Keeps the disks whose metadata is valid and which `common` says carry the common value (one flag per disk).
fn pick_online_disks(online_disks: &mut [Option<Arc<dyn StorageAPI>>], disks: &[Option<Arc<dyn StorageAPI>>], parts_metadata: &[FileInfo], common: impl Iterator<Item = bool>) {
    for (index, is_common) in common.enumerate() {
        online_disks[index] = if parts_metadata[index].is_valid() && is_common { disks[index].clone() } else { None };
    }
}

pub fn count_part_not_success(part_errs: &[i32]) -> i64 {
    let mut count = 0;
    for pe in part_errs {
        if *pe != CHECK_PART_SUCCESS {
            count += 1;
        }
    }
    count
}

// checkObjectWithAllParts sets partsMetadata and onlineDisks when xl.meta is inexistant/corrupted or outdated
// it also checks if the status of each part (corrupted, missing, ok) in each drive
pub async fn check_object_with_all_parts(ctx: &Ctx, online_disks: &mut Vec<Option<Arc<dyn StorageAPI>>>, parts_metadata: &mut Vec<FileInfo>,
    errs: &[Option<Error>], audit: &PartsAudit<'_>,
) -> (HashMap<usize, Vec<i32>>, HashMap<usize, Vec<i32>>) {
    let PartsAudit { latest_meta, filter_by_e_tag, bucket, object, scan_mode } = *audit;
    let nparts = latest_meta.parts.len();
    let mut data_errs_by_disk = zeroed_errs(online_disks.len(), nparts);
    let mut data_errs_by_part = zeroed_errs(nparts, online_disks.len());

    let meta_errs = drop_corrupt_metas(online_disks, parts_metadata, errs, latest_meta, filter_by_e_tag);
    copy_meta_errs_to_part_errs(&meta_errs, &mut data_errs_by_part);

    let check = PartsCheck { ctx, bucket, object, scan_mode, nparts };
    for (i, (online_disk, meta_err)) in online_disks.iter().zip(&meta_errs).enumerate() {
        // a drive that answered with an error or is offline has no metadata to audit
        let (None, Some(disk)) = (meta_err, online_disk) else { continue };
        let metadata = &parts_metadata[i];
        if metadata.deleted || metadata.is_remote() {
            continue;
        }
        check.record(disk, metadata, i, &mut data_errs_by_part).await;
    }

    // Build dataErrs by disk from dataErrs by part
    for (part, errs_of_disks) in &data_errs_by_part {
        for (disk, status) in errs_of_disks.iter().enumerate() {
            data_errs_by_disk.get_mut(&disk).unwrap()[*part] = *status;
        }
    }
    (data_errs_by_disk, data_errs_by_part)
}

// `keys` entries of `len` zeros.
fn zeroed_errs(keys: usize, len: usize) -> HashMap<usize, Vec<i32>> {
    (0..keys).map(|i| (i, vec![0; len])).collect()
}

// Copy meta errors to part errors: a disk whose metadata failed fails every part.
fn copy_meta_errs_to_part_errs(meta_errs: &[Option<Error>], data_errs_by_part: &mut HashMap<usize, Vec<i32>>) {
    for (i, err) in meta_errs.iter().enumerate() {
        let Some(err) = err else { continue };
        let part_err = conv_part_err_to_int(Some(err));
        for errs_of_disks in data_errs_by_part.values_mut() {
            errs_of_disks[i] = part_err;
        }
    }
}

// Whether the erasure distributions in the metadata can be trusted: at most half of the valid, non-delete-marker
// entries disagree with their disk position.
pub(super) fn erasure_distribution_reliable(parts_metadata: &[FileInfo], ndisks: usize) -> bool {
    let mut inconsistent = 0;
    for (i, metadata) in parts_metadata.iter().enumerate() {
        if !metadata.is_valid() || metadata.deleted {
            // Since for majority of the cases erasure.Index matches with erasure.Distribution we can
            // consider the offline disks as consistent.
            continue;
        }
        if metadata.erasure.distribution.len() != ndisks {
            // Erasure distribution seems to have lesser
            // number of items than number of online disks.
            inconsistent += 1;
            continue;
        }
        if metadata.erasure.distribution[i] != metadata.erasure.index {
            // Mismatch indexes with distribution order
            inconsistent += 1;
        }
    }
    inconsistent <= parts_metadata.len() / 2
}
