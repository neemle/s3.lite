//! PORT OF go-src/cmd/erasure-metadata-utils.go (381 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use s3lite_ctx::Ctx;
use crate::vendor::errors;
use crate::pkg::sync::errgroup;
use chrono::{DateTime, Utc};

// time.Time.IsZero() (only year 1; the unix epoch is timeSentinel, a real time)
fn time_IsZero(t: &Timestamp) -> bool {
    t.IsZero()
}

// counterMap type adds GetValueWithQuorum method to a map[T]int used to count occurrences of values of type T.
pub type counterMap<T> = HashMap<T, i64>;

pub trait counterMapExt<T> {
    fn GetValueWithQuorum(&self, quorum: i64) -> (T, bool);
}

impl<T: Clone + Default + std::hash::Hash + Eq> counterMapExt<T> for counterMap<T> {
    // GetValueWithQuorum returns the first key which occurs >= quorum number of times.
    fn GetValueWithQuorum(&self, quorum: i64) -> (T, bool) {
        let zero: T = T::default();
        for (x, count) in self.iter() {
            if *count >= quorum {
                return (x.clone(), true);
            }
        }
        (zero, false)
    }
}

// figure out the most commonVersions across disk that satisfies
// the 'writeQuorum' this function returns "" if quorum cannot
// be achieved and disks have too many inconsistent versions.
pub fn reduceCommonVersions(diskVersions: &[Vec<u8>], writeQuorum: i64) -> Vec<u8> {
    let be_u64 = |b: &[u8]| -> u64 { u64::from_be_bytes(b[..8].try_into().unwrap()) }; // binary.BigEndian.Uint64
    let mut diskVersionsCount: HashMap<u64, i64> = HashMap::new();
    for versions in diskVersions {
        if versions.len() > 0 {
            *diskVersionsCount.entry(be_u64(versions)).or_insert(0) += 1;
        }
    }

    let mut commonVersions: u64 = 0;
    let mut maxCnt: i64 = 0;
    for (versions, count) in diskVersionsCount.iter() {
        if maxCnt < *count {
            maxCnt = *count;
            commonVersions = *versions;
        }
    }

    if maxCnt >= writeQuorum {
        for versions in diskVersions {
            // (Go indexes without a length check and would panic on a drive that returned no versions)
            if versions.len() >= 8 && be_u64(versions) == commonVersions {
                return versions.clone();
            }
        }
    }

    Vec::new()
}

// figure out the most commonVersions across disk that satisfies
// the 'writeQuorum' this function returns '0' if quorum cannot
// be achieved and disks have too many inconsistent versions.
pub fn reduceCommonDataDir(dataDirs: &[String], writeQuorum: i64) -> String {
    let mut dataDir = String::new();
    let mut dataDirsCount: HashMap<String, i64> = HashMap::new();
    for ddir in dataDirs {
        *dataDirsCount.entry(ddir.clone()).or_insert(0) += 1;
    }

    let mut maxCnt: i64 = 0;
    for (ddir, count) in dataDirsCount.iter() {
        if maxCnt < *count {
            maxCnt = *count;
            dataDir = ddir.clone();
        }
    }

    if maxCnt >= writeQuorum {
        return dataDir;
    }

    String::new()
}

// Returns number of errors that occurred the most (incl. nil) and the
// corresponding error value. NB When there is more than one error value that
// occurs maximum number of times, the error value returned depends on how
// golang's map orders keys. This doesn't affect correctness as long as quorum
// value is greater than or equal to simple majority, since none of the equally
// maximal values would occur quorum or more number of times.
pub fn reduceErrs(errs: &[Option<Error>], ignoredErrs: &[&dyn crate::vendor::errors::ErrTarget]) -> (i64, Option<Error>) {
    // map[error]int, keyed by the error's identity (its message), insertion ordered
    let mut errorCounts: Vec<(Option<String>, Option<Error>, i64)> = Vec::new();
    fn bump(errorCounts: &mut Vec<(Option<String>, Option<Error>, i64)>, key: Option<String>, err: Option<Error>) {
        for e in errorCounts.iter_mut() {
            if e.0 == key {
                e.2 += 1;
                return;
            }
        }
        errorCounts.push((key, err, 1));
    }
    for err in errs {
        if let Some(e) = err {
            if IsErrIgnored(e, ignoredErrs) {
                continue;
            }
            // Errors due to context cancellation may be wrapped - group them by context.Canceled.
            if s3lite_ctx::is_canceled(e) {
                bump(&mut errorCounts, Some(s3lite_ctx::CtxError::Canceled.to_string()), Some(anyhow!(s3lite_ctx::CtxError::Canceled.to_string())));
                continue;
            }
            bump(&mut errorCounts, Some(e.to_string()), Some(OwnedErr(&e)));
        } else {
            bump(&mut errorCounts, None, None);
        }
    }

    let mut maxErr: Option<Error> = None;
    let mut maxCnt: i64 = 0;
    for (key, err, count) in errorCounts {
        if maxCnt < count {
            maxCnt = count;
            maxErr = err;
        // Prefer `nil` over other error values with the same
        // number of occurrences.
        } else if maxCnt == count && err.is_none() {
            maxErr = err;
        }
    }
    (maxCnt, maxErr)
}

// reduceQuorumErrs behaves like reduceErrs by only for returning
// values of maximally occurring errors validated against a generic
// quorum number that can be read or write quorum depending on usage.
pub fn reduceQuorumErrs(ctx: &Ctx, errs: &[Option<Error>], ignoredErrs: &[&dyn crate::vendor::errors::ErrTarget], quorum: i64, quorumErr: &Error) -> Option<Error> {
    if contextCanceled(ctx) {
        return Some(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
    }
    let (maxCount, maxErr) = reduceErrs(errs, ignoredErrs);
    if maxCount >= quorum {
        return maxErr;
    }
    Some(OwnedErr(&quorumErr))
}

// reduceReadQuorumErrs behaves like reduceErrs but only for returning
// values of maximally occurring errors validated against readQuorum.
pub fn reduceReadQuorumErrs(ctx: &Ctx, errs: &[Option<Error>], ignoredErrs: &[&dyn crate::vendor::errors::ErrTarget], readQuorum: i64) -> Option<Error> {
    reduceQuorumErrs(ctx, errs, ignoredErrs, readQuorum, ErasureError::ReadQuorum.shared())
}

// reduceWriteQuorumErrs behaves like reduceErrs but only for returning
// values of maximally occurring errors validated against writeQuorum.
pub fn reduceWriteQuorumErrs(ctx: &Ctx, errs: &[Option<Error>], ignoredErrs: &[&dyn crate::vendor::errors::ErrTarget], writeQuorum: i64) -> Option<Error> {
    reduceQuorumErrs(ctx, errs, ignoredErrs, writeQuorum, ErasureError::WriteQuorum.shared())
}

// Similar to 'len(slice)' but returns the actual elements count
// skipping the unallocated elements.
pub fn diskCount(disks: &[Option<Arc<dyn StorageAPI>>]) -> usize {
    let mut diskCount = 0;
    for disk in disks {
        if disk.is_none() {
            continue;
        }
        diskCount += 1;
    }
    diskCount
}

pub use s3lite_types::reloc::erasure::hashOrder;

// Reads all `xl.meta` metadata as a FileInfo slice.
// Returns error slice indicating the failed metadata reads.
pub async fn readAllFileInfo(ctx: &Ctx, disks: &[Option<Arc<dyn StorageAPI>>], origbucket: &str, bucket: &str, object: &str, versionID: &str, readData: bool, healing: bool) -> (Vec<FileInfo>, Vec<Option<Error>>) {
    let mut metadataArray: Vec<FileInfo> = vec![FileInfo::default(); disks.len()];

    let opts = ReadOptions {
        ReadData: readData,
        Healing: healing,
        ..Default::default()
    };

    // TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
    // Read `xl.meta` in parallel across disks.
    let mut futs = Vec::with_capacity(disks.len());
    for index in 0..disks.len() {
        let opts = opts.clone();
        futs.push(async move {
            if disks[index].is_none() {
                return (FileInfo::default(), Some(StorageError::DiskNotFound.into()));
            }
            match disks[index].as_ref().unwrap().ReadVersion(ctx, VersionLoc { origvolume: origbucket.to_string(), path: StoragePath::new(bucket.to_string(), object.to_string()), versionID: versionID.to_string() }, opts).await {
                Ok(fi) => (fi, None),
                Err(err) => (FileInfo::default(), Some(err)),
            }
        });
    }
    let mut errs: Vec<Option<Error>> = Vec::with_capacity(disks.len());
    for (index, (fi, err)) in futures::future::join_all(futs).await.into_iter().enumerate() {
        metadataArray[index] = fi;
        errs.push(err);
    }

    (metadataArray, errs) // g.Wait()
}

// shuffleDisksAndPartsMetadataByIndex this function should be always used by GetObjectNInfo()
// and CompleteMultipartUpload code path, it is not meant to be used with PutObject,
// NewMultipartUpload metadata shuffling.
pub fn shuffleDisksAndPartsMetadataByIndex(disks: &[Option<Arc<dyn StorageAPI>>], metaArr: &[FileInfo], fi: &FileInfo) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<FileInfo>) {
    let mut shuffledDisks: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; disks.len()];
    let mut shuffledPartsMetadata: Vec<FileInfo> = vec![FileInfo::default(); disks.len()];
    let distribution = &fi.Erasure.Distribution;

    let mut inconsistent = 0;
    for (i, meta) in metaArr.iter().enumerate() {
        if disks[i].is_none() {
            // Assuming offline drives as inconsistent,
            // to be safe and fallback to original
            // distribution order.
            inconsistent += 1;
            continue;
        }
        if !meta.IsValid() {
            inconsistent += 1;
            continue;
        }
        if meta.XLV1 != fi.XLV1 {
            inconsistent += 1;
            continue;
        }
        // check if erasure distribution order matches the index
        // position if this is not correct we discard the disk
        // and move to collect others
        if distribution[i] != meta.Erasure.Index {
            inconsistent += 1; // keep track of inconsistent entries
            continue;
        }
        shuffledDisks[meta.Erasure.Index - 1] = disks[i].clone();
        shuffledPartsMetadata[meta.Erasure.Index - 1] = metaArr[i].clone();
    }

    // Inconsistent meta info is with in the limit of
    // expected quorum, proceed with EcIndex based
    // disk order.
    if inconsistent < fi.Erasure.ParityBlocks {
        return (shuffledDisks, shuffledPartsMetadata);
    }

    // fall back to original distribution based order.
    shuffleDisksAndPartsMetadata(disks, metaArr, fi)
}

// Return shuffled partsMetadata depending on fi.Distribution.
// additional validation is attempted and invalid metadata is
// automatically skipped only when fi.ModTime is non-zero
// indicating that this is called during read-phase
pub fn shuffleDisksAndPartsMetadata(disks: &[Option<Arc<dyn StorageAPI>>], partsMetadata: &[FileInfo], fi: &FileInfo) -> (Vec<Option<Arc<dyn StorageAPI>>>, Vec<FileInfo>) {
    let mut shuffledDisks: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; disks.len()];
    let mut shuffledPartsMetadata: Vec<FileInfo> = vec![FileInfo::default(); partsMetadata.len()];
    let distribution = &fi.Erasure.Distribution;

    let init = time_IsZero(&fi.ModTime);
    // Shuffle slice xl metadata for expected distribution.
    for index in 0..partsMetadata.len() {
        if disks[index].is_none() {
            continue;
        }
        if !init && !partsMetadata[index].IsValid() {
            // Check for parts metadata validity for only
            // fi.ModTime is not empty - ModTime is always set,
            // if object was ever written previously.
            continue;
        }
        if !init && fi.XLV1 != partsMetadata[index].XLV1 {
            continue;
        }
        let blockIndex = distribution[index];
        shuffledPartsMetadata[blockIndex - 1] = partsMetadata[index].clone();
        shuffledDisks[blockIndex - 1] = disks[index].clone();
    }
    (shuffledDisks, shuffledPartsMetadata)
}

pub fn shuffleWithDist<T: Clone + Default>(input: &[T], distribution: &[usize]) -> Vec<T> {
    if distribution.is_empty() {
        return input.to_vec();
    }
    let mut shuffled: Vec<T> = vec![T::default(); input.len()];
    for index in 0..input.len() {
        let blockIndex = distribution[index];
        shuffled[blockIndex - 1] = input[index].clone();
    }
    shuffled
}

// Return shuffled partsMetadata depending on distribution.
pub fn shufflePartsMetadata(partsMetadata: &[FileInfo], distribution: &[usize]) -> Vec<FileInfo> {
    shuffleWithDist::<FileInfo>(partsMetadata, distribution)
}

// shuffleCheckParts - shuffle CheckParts slice depending on the
// erasure distribution.
pub fn shuffleCheckParts(parts: &[i32], distribution: &[usize]) -> Vec<i32> {
    shuffleWithDist::<i32>(parts, distribution)
}

// shuffleDisks - shuffle input disks slice depending on the
// erasure distribution. Return shuffled slice of disks with
// their expected distribution.
pub fn shuffleDisks(disks: &[Option<Arc<dyn StorageAPI>>], distribution: &[usize]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    shuffleWithDist::<Option<Arc<dyn StorageAPI>>>(disks, distribution)
}

// evalDisks - returns a new slice of disks where nil is set if
// the corresponding error in errs slice is not nil
pub fn evalDisks(disks: &[Option<Arc<dyn StorageAPI>>], errs: &[Option<Error>]) -> Vec<Option<Arc<dyn StorageAPI>>> {
    if errs.len() != disks.len() {
        bugLogIf(&GlobalContext, anyhow!("unexpected drives/errors slice length"), &[]);
        return Vec::new();
    }
    let mut newDisks: Vec<Option<Arc<dyn StorageAPI>>> = vec![None; disks.len()];
    for index in 0..errs.len() {
        if errs[index].is_none() {
            newDisks[index] = disks[index].clone();
        } else {
            newDisks[index] = None;
        }
    }
    newDisks
}

// calculatePartSizeFromIdx calculates the part size according to input index.
// returns error if totalSize is -1, partSize is 0, partIndex is 0.
pub fn calculatePartSizeFromIdx(ctx: &Ctx, totalSize: i64, partSize: i64, partIndex: i64) -> Result<i64> {
    let mut currPartSize: i64 = 0;
    if totalSize < -1 {
        return Err(RequestError::InvalidArgument.into());
    }
    if partSize == 0 {
        return Err(anyhow::Error::new(PartIndexError::PartSizeZero));
    }
    if partIndex < 1 {
        return Err(anyhow::Error::new(PartIndexError::PartSizeIndex));
    }
    if totalSize == -1 {
        return Ok(-1);
    }
    if totalSize > 0 {
        // Compute the total count of parts
        let partsCount = totalSize / partSize + 1;
        // Return the part's size
        if partIndex < partsCount {
            currPartSize = partSize;
        } else if partIndex == partsCount {
            // Size of last part
            currPartSize = totalSize % partSize;
        } else {
            currPartSize = 0;
        }
    }
    Ok(currPartSize)
}

// list all errors which can be ignored in object operations.
pub struct IgnoredErrsList(Vec<&'static dyn crate::vendor::errors::ErrTarget>);
// SAFETY: the elements are leaked, immutable `anyhow::Error` values (Send + Sync).
unsafe impl Sync for IgnoredErrsList {}
unsafe impl Send for IgnoredErrsList {}
impl std::ops::Deref for IgnoredErrsList {
    type Target = [&'static dyn crate::vendor::errors::ErrTarget];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub static objectOpIgnoredErrs: std::sync::LazyLock<IgnoredErrsList> = std::sync::LazyLock::new(|| {
    let mut v: Vec<&'static dyn crate::vendor::errors::ErrTarget> = Vec::new();
    for e in baseIgnoredErrs.iter() {
        let b: &'static Error = Box::leak(Box::new(OwnedErr(&e)));
        v.push(b);
    }
    let extra: [Error; 3] = [anyhow::Error::new(StorageError::DiskAccessDenied), anyhow::Error::new(StorageError::UnformattedDisk), anyhow::Error::new(StorageError::DiskOngoingReq)];
    for e in extra {
        let b: &'static Error = Box::leak(Box::new(e));
        v.push(b);
    }
    IgnoredErrsList(v)
});

// Failures of a part index or size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum PartIndexError {
    /// Errors specifically generated by calculatePartSizeFromIdx function.
    #[error("Part size cannot be zero")]
    PartSizeZero,
    #[error("Part index cannot be smaller than 1")]
    PartSizeIndex,
}
