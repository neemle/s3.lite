//! PORT OF go-src/cmd/erasure-metadata-utils.go (381 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use s3lite_ctx::Ctx;
use crate::vendor::errors;
use crate::pkg::sync::errgroup;
use chrono::{DateTime, Utc};

// time.Time.IsZero() (only year 1; the unix epoch is timeSentinel, a real time)
fn time_IsZero(t: &Timestamp) -> bool {
    t.is_zero()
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
        if !versions.is_empty() {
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
// The error a vote stands for: nothing (nil), a context cancellation, or the error in that slot of the input.
#[derive(Clone, Copy)]
enum Voted {
    Nil,
    Canceled,
    Slot(usize),
}

// map[error]int, keyed by the error's identity (its message), insertion ordered
fn tallyErrs(errs: &[Option<Error>], ignoredErrs: &[&dyn s3lite_errkit::ErrMatch]) -> Vec<(Option<String>, Voted, i64)> {
    let mut counts: Vec<(Option<String>, Voted, i64)> = Vec::new();
    for (i, err) in errs.iter().enumerate() {
        let (key, voted) = match err {
            None => (None, Voted::Nil),
            Some(e) if IsErrIgnored(e, ignoredErrs) => continue,
            // Errors due to context cancellation may be wrapped - group them by context.Canceled.
            Some(e) if s3lite_ctx::is_canceled(e) => (Some(s3lite_ctx::CtxError::Canceled.to_string()), Voted::Canceled),
            Some(e) => (Some(e.to_string()), Voted::Slot(i)),
        };
        match counts.iter_mut().find(|c| c.0 == key) {
            Some(c) => c.2 += 1,
            None => counts.push((key, voted, 1)),
        }
    }
    counts
}

// The returned error is a copy of one of the errors in `errs`: that failure moves behind a `Shared` which stays in `errs`.
pub fn reduceErrs(errs: &mut [Option<Error>], ignoredErrs: &[&dyn s3lite_errkit::ErrMatch]) -> (i64, Option<Error>) {
    let mut maxVoted = Voted::Nil;
    let mut maxCnt: i64 = 0;
    for (_, voted, count) in tallyErrs(errs, ignoredErrs) {
        if maxCnt < count {
            maxCnt = count;
            maxVoted = voted;
        // Prefer `nil` over other error values with the same
        // number of occurrences.
        } else if maxCnt == count && matches!(voted, Voted::Nil) {
            maxVoted = voted;
        }
    }
    let maxErr = match maxVoted {
        Voted::Nil => None,
        Voted::Canceled => Some(anyhow!(s3lite_ctx::CtxError::Canceled.to_string())),
        Voted::Slot(i) => s3lite_errkit::share_slot(&mut errs[i]),
    };
    (maxCnt, maxErr)
}

// reduceQuorumErrs behaves like reduceErrs by only for returning
// values of maximally occurring errors validated against a generic
// quorum number that can be read or write quorum depending on usage.
pub fn reduceQuorumErrs(ctx: &Ctx, errs: &mut [Option<Error>], ignoredErrs: &[&dyn s3lite_errkit::ErrMatch], quorum: i64, quorumErr: ErasureError) -> Option<Error> {
    if contextCanceled(ctx) {
        return Some(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
    }
    let (maxCount, maxErr) = reduceErrs(errs, ignoredErrs);
    if maxCount >= quorum {
        return maxErr;
    }
    Some(Error::new(quorumErr))
}

// reduceReadQuorumErrs behaves like reduceErrs but only for returning
// values of maximally occurring errors validated against readQuorum.
pub fn reduceReadQuorumErrs(ctx: &Ctx, errs: &mut [Option<Error>], ignoredErrs: &[&dyn s3lite_errkit::ErrMatch], readQuorum: i64) -> Option<Error> {
    reduceQuorumErrs(ctx, errs, ignoredErrs, readQuorum, ErasureError::ReadQuorum)
}

// reduceWriteQuorumErrs behaves like reduceErrs but only for returning
// values of maximally occurring errors validated against writeQuorum.
pub fn reduceWriteQuorumErrs(ctx: &Ctx, errs: &mut [Option<Error>], ignoredErrs: &[&dyn s3lite_errkit::ErrMatch], writeQuorum: i64) -> Option<Error> {
    reduceQuorumErrs(ctx, errs, ignoredErrs, writeQuorum, ErasureError::WriteQuorum)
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
pub struct IgnoredErrsList(Vec<&'static dyn s3lite_errkit::ErrMatch>);
impl std::ops::Deref for IgnoredErrsList {
    type Target = [&'static dyn s3lite_errkit::ErrMatch];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub static objectOpIgnoredErrs: std::sync::LazyLock<IgnoredErrsList> = std::sync::LazyLock::new(|| {
    let extra = [StorageError::DiskAccessDenied, StorageError::UnformattedDisk, StorageError::DiskOngoingReq];
    let v = baseIgnoredErrs.iter().chain(extra.iter()).map(|e| &*Box::leak(Box::new(*e)) as &'static dyn s3lite_errkit::ErrMatch);
    IgnoredErrsList(v.collect())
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
