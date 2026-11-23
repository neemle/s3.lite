//! PORT OF go-src/cmd/erasure-metadata-utils.go (381 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::support::{context_canceled, is_err_ignored};
use s3lite_ports::ports::storage::{StorageAPI, StoragePath, VersionLoc};
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::storage_errors::{BASE_IGNORED_ERRS, StorageError};
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ctx::Ctx;

// The signature of a drive's versions: its first 8 bytes, big endian (a drive that returned fewer has none).
fn version_signature(versions: &[u8]) -> Option<u64> {
    versions.first_chunk::<8>().map(|signature| u64::from_be_bytes(*signature))
}

// figure out the most commonVersions across disk that satisfies
// the 'writeQuorum' this function returns "" if quorum cannot
// be achieved and disks have too many inconsistent versions.
pub fn reduce_common_versions(disk_versions: &[Vec<u8>], write_quorum: i64) -> Vec<u8> {
    // How many drives report each signature, and the versions of the first of them.
    let mut disk_versions_count: HashMap<u64, (i64, &Vec<u8>)> = HashMap::new();
    for versions in disk_versions {
        if let Some(signature) = version_signature(versions) {
            disk_versions_count.entry(signature).or_insert((0, versions)).0 += 1;
        }
    }

    // The most common signature (the greater one wins a tie) if it has the quorum.
    disk_versions_count
        .into_iter()
        .max_by_key(|(signature, (count, _))| (*count, *signature))
        .filter(|(_, (count, _))| *count >= write_quorum)
        .map(|(_, (_, versions))| versions.clone())
        .unwrap_or_default()
}

// figure out the most commonVersions across disk that satisfies
// the 'writeQuorum' this function returns '0' if quorum cannot
// be achieved and disks have too many inconsistent versions.
pub fn reduce_common_data_dir(data_dirs: &[String], write_quorum: i64) -> String {
    let mut data_dirs_count: HashMap<&str, i64> = HashMap::new();
    for data_dir in data_dirs {
        *data_dirs_count.entry(data_dir).or_insert(0) += 1;
    }

    // The most common data dir (the greater one wins a tie) if it has the quorum.
    data_dirs_count
        .into_iter()
        .max_by_key(|(data_dir, count)| (*count, *data_dir))
        .filter(|(_, count)| *count >= write_quorum)
        .map(|(data_dir, _)| data_dir.to_string())
        .unwrap_or_default()
}

// Returns number of errors that occurred the most (incl. nil) and the
// corresponding error value. NB When there is more than one error value that
// occurs maximum number of times, the error value returned depends on how
// golang's map orders keys. This doesn't affect correctness as long as quorum
// value is greater than or equal to simple majority, since none of the equally
// maximal values would occur quorum or more number of times.
// The error a vote stands for: nothing (nil), a context cancellation, or the error in that slot of the input.
#[derive(Clone, Copy)]
enum Voted {
    Nil,
    Canceled,
    Slot(usize),
}

// map[error]int, keyed by the error's identity (its message), insertion ordered
fn tally_errs(errs: &[Option<Error>], ignored_errs: &[&dyn s3lite_errkit::ErrMatch]) -> Vec<(Option<String>, Voted, i64)> {
    let mut counts: Vec<(Option<String>, Voted, i64)> = Vec::new();
    for (i, err) in errs.iter().enumerate() {
        let (key, voted) = match err {
            None => (None, Voted::Nil),
            Some(error) if is_err_ignored(error, ignored_errs) => continue,
            // Errors due to context cancellation may be wrapped - group them by context.Canceled.
            Some(error) if s3lite_ctx::is_canceled(error) => (Some(s3lite_ctx::CtxError::Canceled.to_string()), Voted::Canceled),
            Some(error) => (Some(error.to_string()), Voted::Slot(i)),
        };
        match counts.iter_mut().find(|entry| entry.0 == key) {
            Some(entry) => entry.2 += 1,
            None => counts.push((key, voted, 1)),
        }
    }
    counts
}

// The returned error is a copy of one of the errors in `errs`: that failure moves behind a `Shared` which stays in `errs`.
pub fn reduce_errs(errs: &mut [Option<Error>], ignored_errs: &[&dyn s3lite_errkit::ErrMatch]) -> (i64, Option<Error>) {
    let mut max_voted = Voted::Nil;
    let mut max_cnt: i64 = 0;
    for (_, voted, count) in tally_errs(errs, ignored_errs) {
        if max_cnt < count {
            max_cnt = count;
            max_voted = voted;
        // Prefer `nil` over other error values with the same
        // number of occurrences.
        } else if max_cnt == count && matches!(voted, Voted::Nil) {
            max_voted = voted;
        }
    }
    let max_err = match max_voted {
        Voted::Nil => None,
        Voted::Canceled => Some(anyhow!(s3lite_ctx::CtxError::Canceled.to_string())),
        Voted::Slot(i) => s3lite_errkit::share_slot(&mut errs[i]),
    };
    (max_cnt, max_err)
}

// reduceQuorumErrs behaves like reduceErrs by only for returning
// values of maximally occurring errors validated against a generic
// quorum number that can be read or write quorum depending on usage.
pub(crate) fn reduce_quorum_errs(ctx: &Ctx, errs: &mut [Option<Error>], ignored_errs: &[&dyn s3lite_errkit::ErrMatch], quorum: i64, quorum_err: ErasureError) -> Option<Error> {
    if context_canceled(ctx) {
        return Some(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
    }
    let (max_count, max_err) = reduce_errs(errs, ignored_errs);
    if max_count >= quorum {
        return max_err;
    }
    Some(Error::new(quorum_err))
}

// reduceReadQuorumErrs behaves like reduceErrs but only for returning
// values of maximally occurring errors validated against readQuorum.
pub fn reduce_read_quorum_errs(ctx: &Ctx, errs: &mut [Option<Error>], ignored_errs: &[&dyn s3lite_errkit::ErrMatch], read_quorum: i64) -> Option<Error> {
    reduce_quorum_errs(ctx, errs, ignored_errs, read_quorum, ErasureError::ReadQuorum)
}

// reduceWriteQuorumErrs behaves like reduceErrs but only for returning
// values of maximally occurring errors validated against writeQuorum.
pub fn reduce_write_quorum_errs(ctx: &Ctx, errs: &mut [Option<Error>], ignored_errs: &[&dyn s3lite_errkit::ErrMatch], write_quorum: i64) -> Option<Error> {
    reduce_quorum_errs(ctx, errs, ignored_errs, write_quorum, ErasureError::WriteQuorum)
}

// Similar to 'len(slice)' but returns the actual elements count
// skipping the unallocated elements.
pub fn disk_count(disks: &[Option<Arc<dyn StorageAPI>>]) -> usize {
    let mut disk_count = 0;
    for disk in disks {
        if disk.is_none() {
            continue;
        }
        disk_count += 1;
    }
    disk_count
}

// The object version `xl.meta` is read of: `origbucket` is the bucket the request came for when `bucket` is an
// internal one (empty otherwise), `read_data` also reads the inline data and `healing` marks a read of a heal.
#[derive(Clone, Copy)]
pub struct VersionSource<'a> {
    pub origbucket: &'a str,
    pub bucket: &'a str,
    pub object: &'a str,
    pub version_id: &'a str,
    pub read_data: bool,
    pub healing: bool,
}

// Reads all `xl.meta` metadata as a FileInfo slice.
// Returns error slice indicating the failed metadata reads.
pub async fn read_all_file_info(ctx: &Ctx, disks: &[Option<Arc<dyn StorageAPI>>], source: &VersionSource<'_>) -> (Vec<FileInfo>, Vec<Option<Error>>) {
    let VersionSource { origbucket, bucket, object, version_id, read_data, healing } = *source;
    let options = ReadOptions { read_data, healing, ..Default::default() };

    // Read `xl.meta` in parallel across disks.
    let reads = disks.iter().map(|disk| {
        let options = options.clone();
        async move {
            let Some(disk) = disk else {
                return (FileInfo::default(), Some(StorageError::DiskNotFound.into()));
            };
            let location = VersionLoc { origvolume: origbucket.to_string(), path: StoragePath::new(bucket.to_string(), object.to_string()), version_id: version_id.to_string() };
            match disk.read_version(ctx, location, options).await {
                Ok(file_info) => (file_info, None),
                Err(err) => (FileInfo::default(), Some(err)),
            }
        }
    });
    futures::future::join_all(reads).await.into_iter().unzip()
}

// shuffleDisksAndPartsMetadataByIndex this function should be always used by GetObjectNInfo()
// and CompleteMultipartUpload code path, it is not meant to be used with PutObject,
// NewMultipartUpload metadata shuffling.
pub fn shuffle_disks_and_parts_metadata_by_index(disks: &[Option<Arc<dyn StorageAPI>>], meta_arr: &[FileInfo], file_info: &FileInfo) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<FileInfo>) {
    let mut shuffled_disks: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; disks.len()];
    let mut shuffled_parts_metadata: Vec<FileInfo> = vec![FileInfo::default(); disks.len()];
    let distribution = &file_info.erasure.distribution;

    let mut inconsistent = 0;
    for (i, metadata) in meta_arr.iter().enumerate() {
        if disks[i].is_none() {
            // Assuming offline drives as inconsistent,
            // to be safe and fallback to original
            // distribution order.
            inconsistent += 1;
            continue;
        }
        if !metadata.is_valid() {
            inconsistent += 1;
            continue;
        }
        if metadata.xlv1 != file_info.xlv1 {
            inconsistent += 1;
            continue;
        }
        // check if erasure distribution order matches the index
        // position if this is not correct we discard the disk
        // and move to collect others
        if distribution[i] != metadata.erasure.index {
            inconsistent += 1; // keep track of inconsistent entries
            continue;
        }
        shuffled_disks[metadata.erasure.index - 1] = disks[i].clone();
        shuffled_parts_metadata[metadata.erasure.index - 1] = meta_arr[i].clone();
    }

    // Inconsistent meta info is with in the limit of
    // expected quorum, proceed with EcIndex based
    // disk order.
    if inconsistent < file_info.erasure.parity_blocks {
        return (shuffled_disks, shuffled_parts_metadata);
    }

    // fall back to original distribution based order.
    shuffle_disks_and_parts_metadata(disks, meta_arr, file_info)
}

// Return shuffled partsMetadata depending on fi.Distribution.
// additional validation is attempted and invalid metadata is
// automatically skipped only when fi.ModTime is non-zero
// indicating that this is called during read-phase
pub fn shuffle_disks_and_parts_metadata(disks: &[Option<Arc<dyn StorageAPI>>], parts_metadata: &[FileInfo], file_info: &FileInfo) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<FileInfo>) {
    let mut shuffled_disks: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; disks.len()];
    let mut shuffled_parts_metadata: Vec<FileInfo> = vec![FileInfo::default(); parts_metadata.len()];
    let distribution = &file_info.erasure.distribution;

    let init = file_info.mod_time.is_zero();
    // Shuffle slice xl metadata for expected distribution.
    for index in 0..parts_metadata.len() {
        if disks[index].is_none() {
            continue;
        }
        if !init && !parts_metadata[index].is_valid() {
            // Check for parts metadata validity for only
            // fi.ModTime is not empty - ModTime is always set,
            // if object was ever written previously.
            continue;
        }
        if !init && file_info.xlv1 != parts_metadata[index].xlv1 {
            continue;
        }
        let block_index = distribution[index];
        shuffled_parts_metadata[block_index - 1] = parts_metadata[index].clone();
        shuffled_disks[block_index - 1] = disks[index].clone();
    }
    (shuffled_disks, shuffled_parts_metadata)
}

pub fn shuffle_with_dist<T: Clone + Default>(input: &[T], distribution: &[usize]) -> Vec<T> {
    if distribution.is_empty() {
        return input.to_vec();
    }
    let mut shuffled: Vec<T> = vec![T::default(); input.len()];
    for index in 0..input.len() {
        let block_index = distribution[index];
        shuffled[block_index - 1] = input[index].clone();
    }
    shuffled
}

// Return shuffled partsMetadata depending on distribution.
pub fn shuffle_parts_metadata(parts_metadata: &[FileInfo], distribution: &[usize]) -> Vec<FileInfo> {
    shuffle_with_dist::<FileInfo>(parts_metadata, distribution)
}

// shuffleCheckParts - shuffle CheckParts slice depending on the
// erasure distribution.
pub fn shuffle_check_parts(parts: &[i32], distribution: &[usize]) -> Vec<i32> {
    shuffle_with_dist::<i32>(parts, distribution)
}

// shuffleDisks - shuffle input disks slice depending on the
// erasure distribution. Return shuffled slice of disks with
// their expected distribution.
pub fn shuffle_disks(disks: &[Option<Arc<dyn StorageAPI>>], distribution: &[usize]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    shuffle_with_dist::<Option<Arc<dyn StorageAPI>>>(disks, distribution)
}

// evalDisks - returns a new slice of disks where nil is set if
// the corresponding error in errs slice is not nil
pub fn eval_disks(disks: &[Option<Arc<dyn StorageAPI>>], errs: &[Option<Error>]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    disks.iter().zip(errs).map(|(disk, error)| disk.clone().filter(|_| error.is_none())).collect()
}

// list all errors which can be ignored in object operations.
pub struct IgnoredErrsList(Vec<&'static dyn s3lite_errkit::ErrMatch>);
impl std::ops::Deref for IgnoredErrsList {
    type Target = [&'static dyn s3lite_errkit::ErrMatch];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub static OBJECT_OP_IGNORED_ERRS: std::sync::LazyLock<IgnoredErrsList> = std::sync::LazyLock::new(|| {
    let extra = [StorageError::DiskAccessDenied, StorageError::UnformattedDisk, StorageError::DiskOngoingReq];
    let ignored = BASE_IGNORED_ERRS.iter().chain(extra.iter()).map(|matcher| &*Box::leak(Box::new(*matcher)) as &'static dyn s3lite_errkit::ErrMatch);
    IgnoredErrsList(ignored.collect())
});
