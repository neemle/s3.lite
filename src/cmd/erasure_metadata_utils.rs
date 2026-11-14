//! PORT OF go-src/cmd/erasure-metadata-utils.go (381 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
use crate::vendor::context::{self, Context};
use crate::vendor::errors;
use crate::pkg::sync::errgroup;
use chrono::{DateTime, Utc};

// time.Time.IsZero() (year 1, or the chrono default epoch)
fn time_IsZero(t: &DateTime<Utc>) -> bool {
    (t.timestamp() == -62135596800 && t.timestamp_subsec_nanos() == 0) || (t.timestamp() == 0 && t.timestamp_subsec_nanos() == 0)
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
            if errors::Is(e, &*context::Canceled) {
                bump(&mut errorCounts, Some(context::Canceled.to_string()), Some(anyhow!(context::Canceled.to_string())));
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
pub fn reduceQuorumErrs(ctx: &Context, errs: &[Option<Error>], ignoredErrs: &[&dyn crate::vendor::errors::ErrTarget], quorum: i64, quorumErr: &Error) -> Option<Error> {
    if contextCanceled(ctx) {
        return Some(context::Canceled.clone().into());
    }
    let (maxCount, maxErr) = reduceErrs(errs, ignoredErrs);
    if maxCount >= quorum {
        return maxErr;
    }
    Some(OwnedErr(&quorumErr))
}

// reduceReadQuorumErrs behaves like reduceErrs but only for returning
// values of maximally occurring errors validated against readQuorum.
pub fn reduceReadQuorumErrs(ctx: &Context, errs: &[Option<Error>], ignoredErrs: &[&dyn crate::vendor::errors::ErrTarget], readQuorum: i64) -> Option<Error> {
    reduceQuorumErrs(ctx, errs, ignoredErrs, readQuorum, &errErasureReadQuorum)
}

// reduceWriteQuorumErrs behaves like reduceErrs but only for returning
// values of maximally occurring errors validated against writeQuorum.
pub fn reduceWriteQuorumErrs(ctx: &Context, errs: &[Option<Error>], ignoredErrs: &[&dyn crate::vendor::errors::ErrTarget], writeQuorum: i64) -> Option<Error> {
    reduceQuorumErrs(ctx, errs, ignoredErrs, writeQuorum, &errErasureWriteQuorum)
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

// hashOrder - hashes input key to return consistent
// hashed integer slice. Returned integer order is salted
// with an input key. This results in consistent order.
// NOTE: collisions are fine, we are not looking for uniqueness
// in the slices returned.
pub fn hashOrder(key: &str, cardinality: i64) -> Vec<usize> {
    if cardinality <= 0 {
        // Returns an empty int slice for cardinality < 0.
        return Vec::new();
    }

    let cardinality = cardinality as usize;
    let mut nums: Vec<usize> = vec![0; cardinality];
    let keyCrc = crc32fast::hash(key.as_bytes()); // crc32.Checksum(.., crc32.IEEETable)

    let start = (keyCrc % (cardinality as u32)) as usize;
    for i in 1..=cardinality {
        nums[i - 1] = 1 + ((start + i) % cardinality);
    }
    nums
}

// Reads all `xl.meta` metadata as a FileInfo slice.
// Returns error slice indicating the failed metadata reads.
pub async fn readAllFileInfo(ctx: &Context, disks: &[Option<Arc<dyn StorageAPI>>], origbucket: &str, bucket: &str, object: &str, versionID: &str, readData: bool, healing: bool) -> (Vec<FileInfo>, Vec<Option<Error>>) {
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
                return (FileInfo::default(), Some(errDiskNotFound.clone().into()));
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

// Errors specifically generated by calculatePartSizeFromIdx function.
pub static errPartSizeZero: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Part size cannot be zero");
pub static errPartSizeIndex: crate::vendor::errors::SentinelErr = crate::vendor::errors::SentinelErr::new("Part index cannot be smaller than 1");

// calculatePartSizeFromIdx calculates the part size according to input index.
// returns error if totalSize is -1, partSize is 0, partIndex is 0.
pub fn calculatePartSizeFromIdx(ctx: &Context, totalSize: i64, partSize: i64, partIndex: i64) -> Result<i64> {
    let mut currPartSize: i64 = 0;
    if totalSize < -1 {
        return Err(errInvalidArgument.clone().into());
    }
    if partSize == 0 {
        return Err(OwnedErr(&errPartSizeZero));
    }
    if partIndex < 1 {
        return Err(OwnedErr(&errPartSizeIndex));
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
