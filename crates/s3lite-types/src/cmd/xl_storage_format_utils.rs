//! PORT OF go-src/cmd/xl-storage-format-utils.go (208 lines)
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::{FileInfo, FileInfoVersions};
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v2::{FileInfoRequest, XlMetaBuf, XlMetaV2, is_indexed_meta_v2};
use crate::prelude::Result;
use crate::reloc::erasure::TIME_SENTINEL1970;
use crate::reloc::usage_cache::msgp;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use xxhash_rust::xxh3;

/// getFileInfoVersions partitions this object's versions such that,
///   - fivs.Versions has all the non-free versions
///   - fivs.FreeVersions has all the free versions
///
/// if inclFreeVersions is true all the versions are in fivs.Versions, free and non-free versions alike.
/// Otherwise IsLatest, SuccessorModTime and LatestModTime are those of the
/// non-free versions.
///
/// Only healing needs the free versions among the versions. Free versions are
/// not versions of the object, and lifecycle evaluation, listings and data
/// movement must not count them.
pub fn get_file_info_versions(xl_meta_buf_: &[u8], volume: &str, path_: &str, incl_free_versions: bool) -> Result<FileInfoVersions> {
    let mut fivs = get_all_file_info_versions(xl_meta_buf_, volume, path_, true)?;

    // If inclFreeVersions is false, partition the versions in fivs.Versions
    // such that finally fivs.Versions has
    // all the non-free versions and fivs.FreeVersions has all the free
    // versions.
    let mut n: usize = 0;
    for index in 0..fivs.versions.len() {
        let file_info = fivs.versions[index].clone();
        // filter our tier object delete marker
        if file_info.tier_free_version() {
            if !incl_free_versions {
                fivs.free_versions.push(file_info);
            }
        } else {
            if !incl_free_versions {
                fivs.versions[n] = file_info;
            }
            n += 1;
        }
    }
    if !incl_free_versions {
        fivs.versions.truncate(n);
        relink_non_free_versions(&mut fivs);
    }
    // Update numversions
    for i in 0..fivs.versions.len() {
        fivs.versions[i].num_versions = n as isize;
    }
    Ok(fivs)
}

/// A free version is not a version of the object. The latest version, and the successor of each other version,
/// is among the rest.
fn relink_non_free_versions(fivs: &mut FileInfoVersions) {
    for i in 0..fivs.versions.len() {
        fivs.versions[i].is_latest = i == 0;
        fivs.versions[i].successor_mod_time = Default::default();
        if i > 0 {
            fivs.versions[i].successor_mod_time = fivs.versions[i - 1].mod_time.clone();
        }
    }
    if !fivs.versions.is_empty() {
        fivs.latest_mod_time = fivs.versions[0].mod_time.clone();
    }
}

/// corruptGuard runs the decode of an xl.meta and turns a panic in it into StorageError::FileCorrupt. Metadata read from a
/// drive is untrusted: a damaged file must make that one drive a faulty candidate for the object (quorum and
/// healing take it from there), it must not take the process down. Allocation sizes are bounded where the
/// decoders read a count; this is the net for anything else (an unwrap on a missing variant, an index out of
/// range).
pub(crate) fn corrupt_guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(StorageError::FileCorrupt.into()))
}

pub fn get_all_file_info_versions(xl_meta_buf_: &[u8], volume: &str, path_: &str, all_parts: bool) -> Result<FileInfoVersions> {
    corrupt_guard(|| get_all_file_info_versions_unguarded(xl_meta_buf_, volume, path_, all_parts))
}

fn get_all_file_info_versions_unguarded(xl_meta_buf_: &[u8], volume: &str, path_: &str, all_parts: bool) -> Result<FileInfoVersions> {
    let result: Result<Vec<FileInfo>>;

    let (buffer, _) = is_indexed_meta_v2(xl_meta_buf_)?;
    if let Some(buffer) = buffer {
        result = buffer.list_versions(volume, path_, all_parts);
    } else {
        let mut xl_meta = XlMetaV2::default();
        xl_meta.load_or_convert(xl_meta_buf_)?;
        result = xl_meta.list_versions(volume, path_, all_parts);
    }
    let mut versions = result?;
    if versions.len() == 0 {
        // This special case is needed to handle len(xlMeta.versions) == 0
        versions = vec![
            FileInfo {
                volume: volume.to_string(),
                name: path_.to_string(),
                deleted: true,
                is_latest: true,
                mod_time: TIME_SENTINEL1970.clone(),
                ..Default::default()
            },
        ];
    }

    Ok(FileInfoVersions {
        volume: volume.to_string(),
        name: path_.to_string(),
        latest_mod_time: versions[0].mod_time.clone(),
        versions: versions,
        ..Default::default()
    })
}

#[derive(Clone, Default)]
pub struct FileInfoOpts {
    pub incl_free_versions: bool,
    pub data: bool,
}

pub fn get_file_info(xl_meta_buf_: &[u8], volume: &str, path_: &str, version_id: &str, options: FileInfoOpts) -> Result<FileInfo> {
    corrupt_guard(|| get_file_info_unguarded(xl_meta_buf_, volume, path_, version_id, options))
}

fn get_file_info_unguarded(xl_meta_buf_: &[u8], volume: &str, path_: &str, version_id: &str, options: FileInfoOpts) -> Result<FileInfo> {
    let (buffer, data) = is_indexed_meta_v2(xl_meta_buf_)?;
    let (mut file_info, in_data) = if let Some(buffer) = buffer {
        (file_info_from_indexed(&buffer, volume, path_, version_id)?, data)
    } else {
        let mut xl_meta = XlMetaV2::default();
        xl_meta.load_or_convert(xl_meta_buf_)?;
        if xl_meta.versions.len() == 0 {
            // This special case is needed to handle len(xlMeta.versions) == 0
            return Ok(no_versions_file_info(volume, path_, version_id));
        }
        let request = FileInfoRequest { volume, path: path_, version_id, incl_free_vers: options.incl_free_versions, all_parts: true };
        let file_info = xl_meta.to_file_info_for(&request)?;
        (file_info, xl_meta.data.clone())
    };
    if !options.data {
        return Ok(file_info);
    }
    let mut version_id = file_info.version_id.clone();
    if version_id == "" {
        version_id = NULL_VERSION_ID.to_string();
    }

    file_info.data = in_data.find(&version_id).map(<[u8]>::to_vec);
    if file_info.data.as_ref().map_or(0, std::vec::Vec::len) == 0 {
        // PR #11758 used DataDir, preserve it
        // for users who might have used master
        // branch
        file_info.data = in_data.find(&file_info.data_dir).map(<[u8]>::to_vec);
    }
    Ok(file_info)
}

/// The FileInfo of an object whose xl.meta holds no versions at all.
fn no_versions_file_info(volume: &str, path_: &str, version_id: &str) -> FileInfo {
    FileInfo {
        volume: volume.to_string(),
        name: path_.to_string(),
        version_id: version_id.to_string(),
        deleted: true,
        is_latest: true,
        mod_time: TIME_SENTINEL1970.clone(),
        ..Default::default()
    }
}

/// Resolves the FileInfo of an indexed xl.meta buffer; an empty version list reads as a deleted object.
fn file_info_from_indexed(buffer: &XlMetaBuf, volume: &str, path_: &str, version_id: &str) -> Result<FileInfo> {
    match buffer.to_file_info(volume, path_, version_id, true) {
        Ok(f) => Ok(f),
        // This special case is needed to handle len(xlMeta.versions) == 0
        Err(error) if error.to_string() == StorageError::FileNotFound.to_string() => {
            Ok(no_versions_file_info(volume, path_, version_id))
        }
        Err(error) => Err(error),
    }
}

/// hashDeterministicString will return a deterministic hash for the map values.
/// Trivial collisions are avoided, but this is by no means a strong hash.
pub(crate) fn hash_deterministic_string<'a>(map: impl IntoIterator<Item = (&'a String, &'a String)>) -> u64 {
    // Seed (random)
    let mut crc: u64 = 0xc2b40bbac11a7295;
    // Xor each value to make order independent
    for (k, value) in map {
        // Separate key and value with an individual xor with a random number.
        // Add values of each, so they cannot be trivially collided.
        crc ^= (xxh3::xxh3_64(&msgp::go_string_to_bytes(k)) ^ 0x4ee3bbaf7ab2506b).wrapping_add(xxh3::xxh3_64(&msgp::go_string_to_bytes(value)) ^ 0x8da4c8da66194257);
    }
    crc
}

/// hashDeterministicBytes will return a deterministic (weak) hash for the map values.
/// Trivial collisions are avoided, but this is by no means a strong hash.
pub(crate) fn hash_deterministic_bytes<'a>(map: impl IntoIterator<Item = (&'a String, &'a Vec<u8>)>) -> u64 {
    let mut crc: u64 = 0x1bbc7e1dde654743;
    for (k, value) in map {
        crc ^= (xxh3::xxh3_64(&msgp::go_string_to_bytes(k)) ^ 0x4ee3bbaf7ab2506b).wrapping_add(xxh3::xxh3_64(value) ^ 0x8da4c8da66194257);
    }
    crc
}
