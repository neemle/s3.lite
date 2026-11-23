use std::collections::HashMap;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_kernel::domain::kernel::units;
use crate::reloc::usage_cache::part_00_vocabulary::{
    DATA_USAGE_BUCKET_LEN, DATA_USAGE_VERSION_LEN, OBJECTS_HISTOGRAM_INTERVALS,
    OBJECTS_HISTOGRAM_INTERVALS_V1, OBJECTS_VERSION_COUNT_INTERVALS,
};
use crate::reloc::usage_cache::part_01_data_usage_hash::{
    DataUsageCache, DataUsageEntry, DataUsageHash, SizeHistogram, SizeHistogramV1,
    VersionsHistogram,
};
use crate::reloc::usage_cache::part_04_impl_data_usage_cache::hash_path;

impl SizeHistogram {
    // add a size to the histogram.
    pub fn add(&mut self, size: i64) {
        let size_histogram = self;
        // Fetch the histogram interval corresponding
        // to the passed object size.
        for (i, interval) in OBJECTS_HISTOGRAM_INTERVALS.iter().enumerate() {
            if size >= interval.start && size <= interval.end {
                size_histogram.0[i] += 1;
                break;
            }
        }
    }

    // mergeV1 is used to migrate data usage cache from sizeHistogramV1 to
    // sizeHistogram
    pub(crate) fn merge_v1(&mut self, legacy: &SizeHistogramV1) {
        let size_histogram = self;
        let (mut oidx, mut nidx): (usize, usize) = (0, 0);
        while oidx < legacy.0.len() {
            let (int_old, int_new) = (&OBJECTS_HISTOGRAM_INTERVALS_V1[oidx], &OBJECTS_HISTOGRAM_INTERVALS[nidx]);
            // skip intervals that aren't common to both histograms
            if int_old.start != int_new.start || int_old.end != int_new.end {
                nidx += 1;
                continue;
            }
            size_histogram.0[nidx] += legacy.0[oidx];
            oidx += 1;
            nidx += 1;
        }
    }

    // toMap returns the map to a map[string]uint64.
    pub fn to_map(&self) -> HashMap<String, u64> {
        let size_histogram = self;
        let mut res: HashMap<String, u64> = HashMap::with_capacity(DATA_USAGE_BUCKET_LEN);
        let mut spl_count: u64 = 0;
        for (i, count) in size_histogram.0.iter().copied().enumerate() {
            let sz_int = &OBJECTS_HISTOGRAM_INTERVALS[i];
            if units::KIB as i64 == sz_int.start && sz_int.end == units::MIB as i64 - 1 {
                // spl interval: [1024B, 1MiB)
                res.insert(sz_int.name.to_string(), spl_count);
            } else if units::KIB as i64 <= sz_int.start && sz_int.end <= units::MIB as i64 - 1 {
                // intervals that fall within the spl interval above; they
                // appear earlier in this array of intervals, see
                // ObjectsHistogramIntervals
                spl_count += count;
                // fallthrough
                res.insert(sz_int.name.to_string(), count);
            } else {
                res.insert(sz_int.name.to_string(), count);
            }
        }
        res
    }
}

impl VersionsHistogram {
    // add a version count to the histogram.
    pub fn add(&mut self, versions: u64) {
        let versions_histogram = self;
        // The intervals follow each other from zero: the first one that ends at or after the count holds it.
        if let Some(index) = OBJECTS_VERSION_COUNT_INTERVALS.iter().position(|interval| versions <= interval.end as u64) {
            versions_histogram.0[index] += 1;
        }
    }

    // toMap returns the map to a map[string]uint64.
    pub fn to_map(&self) -> HashMap<String, u64> {
        let versions_histogram = self;
        let mut res: HashMap<String, u64> = HashMap::with_capacity(DATA_USAGE_VERSION_LEN);
        for (i, count) in versions_histogram.0.iter().copied().enumerate() {
            res.insert(OBJECTS_VERSION_COUNT_INTERVALS[i].name.to_string(), count);
        }
        res
    }
}

impl DataUsageCache {
    // sizeRecursive returns the path as a flattened entry.
    pub fn size_recursive(&self, path: &str) -> Option<DataUsageEntry> {
        let root = self.find(path);
        if root.as_ref().is_none_or(|root| root.children.len() == 0) {
            return root;
        }
        let flat = self.flatten(root.unwrap());
        Some(flat)
    }

    // totalChildrenRec returns the total number of children recorded.
    pub(crate) fn total_children_rec(&self, path: &str) -> usize {
        let root = self.find(path);
        if root.as_ref().is_none_or(|root| root.children.len() == 0) {
            return 0;
        }
        let root = root.unwrap();
        let mut n = root.children.len();
        for ch in root.children.iter() {
            n += self.total_children_rec(ch);
        }
        n
    }

    // root returns the root of the cache.
    pub fn root(&self) -> Option<DataUsageEntry> {
        self.find(&self.info.name)
    }

    // rootHash returns the root of the cache.
    pub(crate) fn root_hash(&self) -> DataUsageHash {
        hash_path(&self.info.name)
    }

    // clone returns a copy of the cache with no references to the existing.
    pub fn clone_(&self) -> DataUsageCache {
        let mut clone = DataUsageCache {
            info: self.info.clone(),
            cache: HashMap::with_capacity(self.cache.len()),
        };
        for (k, value) in self.cache.iter() {
            clone.cache.insert(k.clone(), value.clone_());
        }
        clone
    }

    // merge root of other into d.
    // children of root will be flattened before being merged.
    // Last update time will be set to the last updated.
    pub fn merge(&mut self, other: DataUsageCache) {
        let data_usage_cache = self;
        let mut existing_root = data_usage_cache.root();
        let other_root = other.root();
        if existing_root.is_none() && other_root.is_none() {
            return;
        }
        if other_root.is_none() {
            return;
        }
        let other_root = other_root.unwrap();
        if existing_root.is_none() {
            *data_usage_cache = other.clone_();
            return;
        }
        if other.info.last_update > data_usage_cache.info.last_update {
            data_usage_cache.info.last_update = other.info.last_update;
        }
        existing_root.as_mut().unwrap().merge(other_root.clone());
        let e_hash = data_usage_cache.root_hash();
        for key in other_root.children.iter() {
            let entry = other.cache.get(key).cloned().unwrap_or_default();
            let flat = other.flatten(entry);
            let mut existing = data_usage_cache.cache.get(key).cloned().unwrap_or_default();
            // If not found, merging simply adds.
            existing.merge(flat);
            data_usage_cache.replace_hashed(&DataUsageHash(key.clone()), Some(&e_hash), existing);
        }
    }
}

// dataUsageCacheVer indicates the cache version.
// Bumping the cache version will drop data from previous versions
// and write new data with the new version.
pub(crate) const DATA_USAGE_CACHE_VER_CURRENT: u8 = 8;
pub(crate) const DATA_USAGE_CACHE_VER_V9: u8 = 9; // Retired access-tier cache; only adds the ignored "hts" entry key.
pub(crate) const DATA_USAGE_CACHE_VER_V7: u8 = 7;
pub(crate) const DATA_USAGE_CACHE_VER_V6: u8 = 6;
pub(crate) const DATA_USAGE_CACHE_VER_V5: u8 = 5;
pub(crate) const DATA_USAGE_CACHE_VER_V4: u8 = 4;
pub(crate) const DATA_USAGE_CACHE_VER_V3: u8 = 3;
pub(crate) const DATA_USAGE_CACHE_VER_V2: u8 = 2;
pub(crate) const DATA_USAGE_CACHE_VER_V1: u8 = 1;
