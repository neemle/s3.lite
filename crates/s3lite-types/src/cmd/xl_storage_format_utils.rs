//! PORT OF go-src/cmd/xl-storage-format-utils.go (208 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::collections::HashMap;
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
pub fn getFileInfoVersions(xlMetaBuf_: &[u8], volume: &str, path_: &str, inclFreeVersions: bool) -> Result<FileInfoVersions> {
    let mut fivs = getAllFileInfoVersions(xlMetaBuf_, volume, path_, true)?;

    // If inclFreeVersions is false, partition the versions in fivs.Versions
    // such that finally fivs.Versions has
    // all the non-free versions and fivs.FreeVersions has all the free
    // versions.
    let mut n: usize = 0;
    for idx in 0..fivs.Versions.len() {
        let fi = fivs.Versions[idx].clone();
        // filter our tier object delete marker
        if fi.TierFreeVersion() {
            if !inclFreeVersions {
                fivs.FreeVersions.push(fi);
            }
        } else {
            if !inclFreeVersions {
                fivs.Versions[n] = fi;
            }
            n += 1;
        }
    }
    if !inclFreeVersions {
        fivs.Versions.truncate(n);
        relink_non_free_versions(&mut fivs);
    }
    // Update numversions
    for i in 0..fivs.Versions.len() {
        fivs.Versions[i].NumVersions = n as isize;
    }
    Ok(fivs)
}

/// A free version is not a version of the object. The latest version, and the successor of each other version,
/// is among the rest.
fn relink_non_free_versions(fivs: &mut FileInfoVersions) {
    for i in 0..fivs.Versions.len() {
        fivs.Versions[i].IsLatest = i == 0;
        fivs.Versions[i].SuccessorModTime = Default::default();
        if i > 0 {
            fivs.Versions[i].SuccessorModTime = fivs.Versions[i - 1].ModTime.clone();
        }
    }
    if !fivs.Versions.is_empty() {
        fivs.LatestModTime = fivs.Versions[0].ModTime.clone();
    }
}

/// corruptGuard runs the decode of an xl.meta and turns a panic in it into StorageError::FileCorrupt. Metadata read from a
/// drive is untrusted: a damaged file must make that one drive a faulty candidate for the object (quorum and
/// healing take it from there), it must not take the process down. Allocation sizes are bounded where the
/// decoders read a count; this is the net for anything else (an unwrap on a missing variant, an index out of
/// range).
pub fn corruptGuard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(StorageError::FileCorrupt.into()))
}

pub fn getAllFileInfoVersions(xlMetaBuf_: &[u8], volume: &str, path_: &str, allParts: bool) -> Result<FileInfoVersions> {
    corruptGuard(|| getAllFileInfoVersionsUnguarded(xlMetaBuf_, volume, path_, allParts))
}

fn getAllFileInfoVersionsUnguarded(xlMetaBuf_: &[u8], volume: &str, path_: &str, allParts: bool) -> Result<FileInfoVersions> {
    let r: Result<Vec<FileInfo>>;

    let (buf, _) = isIndexedMetaV2(xlMetaBuf_)?;
    if let Some(buf) = buf {
        r = buf.ListVersions(volume, path_, allParts);
    } else {
        let mut xlMeta = xlMetaV2::default();
        xlMeta.LoadOrConvert(xlMetaBuf_)?;
        r = xlMeta.ListVersions(volume, path_, allParts);
    }
    let mut versions = r?;
    if versions.len() == 0 {
        // This special case is needed to handle len(xlMeta.versions) == 0
        versions = vec![
            FileInfo {
                Volume: volume.to_string(),
                Name: path_.to_string(),
                Deleted: true,
                IsLatest: true,
                ModTime: timeSentinel1970.clone(),
                ..Default::default()
            },
        ];
    }

    Ok(FileInfoVersions {
        Volume: volume.to_string(),
        Name: path_.to_string(),
        LatestModTime: versions[0].ModTime.clone(),
        Versions: versions,
        ..Default::default()
    })
}

#[derive(Clone, Default)]
pub struct fileInfoOpts {
    pub InclFreeVersions: bool,
    pub Data: bool,
}

pub fn getFileInfo(xlMetaBuf_: &[u8], volume: &str, path_: &str, versionID: &str, opts: fileInfoOpts) -> Result<FileInfo> {
    corruptGuard(|| getFileInfoUnguarded(xlMetaBuf_, volume, path_, versionID, opts))
}

fn getFileInfoUnguarded(xlMetaBuf_: &[u8], volume: &str, path_: &str, versionID: &str, opts: fileInfoOpts) -> Result<FileInfo> {
    let (buf, data) = isIndexedMetaV2(xlMetaBuf_)?;
    let (mut fi, inData) = if let Some(buf) = buf {
        (file_info_from_indexed(&buf, volume, path_, versionID)?, data)
    } else {
        let mut xlMeta = xlMetaV2::default();
        xlMeta.LoadOrConvert(xlMetaBuf_)?;
        if xlMeta.versions.len() == 0 {
            // This special case is needed to handle len(xlMeta.versions) == 0
            return Ok(no_versions_file_info(volume, path_, versionID));
        }
        let req = FileInfoRequest { volume, path: path_, versionID, inclFreeVers: opts.InclFreeVersions, allParts: true };
        let fi = xlMeta.ToFileInfoFor(&req)?;
        (fi, xlMeta.data.clone())
    };
    if !opts.Data {
        return Ok(fi);
    }
    let mut versionID = fi.VersionID.clone();
    if versionID == "" {
        versionID = nullVersionID.to_string();
    }

    fi.Data = inData.find(&versionID).map(<[u8]>::to_vec);
    if fi.Data.as_ref().map_or(0, std::vec::Vec::len) == 0 {
        // PR #11758 used DataDir, preserve it
        // for users who might have used master
        // branch
        fi.Data = inData.find(&fi.DataDir).map(<[u8]>::to_vec);
    }
    Ok(fi)
}

/// The FileInfo of an object whose xl.meta holds no versions at all.
fn no_versions_file_info(volume: &str, path_: &str, versionID: &str) -> FileInfo {
    FileInfo {
        Volume: volume.to_string(),
        Name: path_.to_string(),
        VersionID: versionID.to_string(),
        Deleted: true,
        IsLatest: true,
        ModTime: timeSentinel1970.clone(),
        ..Default::default()
    }
}

/// Resolves the FileInfo of an indexed xl.meta buffer; an empty version list reads as a deleted object.
fn file_info_from_indexed(buf: &xlMetaBuf, volume: &str, path_: &str, versionID: &str) -> Result<FileInfo> {
    match buf.ToFileInfo(volume, path_, versionID, true) {
        Ok(f) => Ok(f),
        // This special case is needed to handle len(xlMeta.versions) == 0
        Err(err) if buf.0.len() != 0 && err.to_string() == StorageError::FileNotFound.to_string() => {
            Ok(no_versions_file_info(volume, path_, versionID))
        }
        Err(err) => Err(err),
    }
}

/// hashDeterministicString will return a deterministic hash for the map values.
/// Trivial collisions are avoided, but this is by no means a strong hash.
pub fn hashDeterministicString<'a>(m: impl IntoIterator<Item = (&'a String, &'a String)>) -> u64 {
    // Seed (random)
    let mut crc: u64 = 0xc2b40bbac11a7295;
    // Xor each value to make order independent
    for (k, v) in m {
        // Separate key and value with an individual xor with a random number.
        // Add values of each, so they cannot be trivially collided.
        crc ^= (xxh3::xxh3_64(&msgp::GoStringToBytes(k)) ^ 0x4ee3bbaf7ab2506b).wrapping_add(xxh3::xxh3_64(&msgp::GoStringToBytes(v)) ^ 0x8da4c8da66194257);
    }
    crc
}

/// hashDeterministicBytes will return a deterministic (weak) hash for the map values.
/// Trivial collisions are avoided, but this is by no means a strong hash.
pub fn hashDeterministicBytes<'a>(m: impl IntoIterator<Item = (&'a String, &'a Vec<u8>)>) -> u64 {
    let mut crc: u64 = 0x1bbc7e1dde654743;
    for (k, v) in m {
        crc ^= (xxh3::xxh3_64(&msgp::GoStringToBytes(k)) ^ 0x4ee3bbaf7ab2506b).wrapping_add(xxh3::xxh3_64(v) ^ 0x8da4c8da66194257);
    }
    crc
}
