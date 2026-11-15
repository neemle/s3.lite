use crate::prelude::*;
use std::io::{Read, Write};
use chrono::{DateTime, Utc};
use rand::Rng;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;
use tokio::sync::mpsc;
use s3lite_gostd::vendor::context::Context;
use s3lite_madmin as madmin;
use s3lite_kernel::domain::kernel::units;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use super::*;

impl sizeHistogram {
    // add a size to the histogram.
    pub fn add(&mut self, size: i64) {
        let h = self;
        // Fetch the histogram interval corresponding
        // to the passed object size.
        for (i, interval) in ObjectsHistogramIntervals.iter().enumerate() {
            if size >= interval.start && size <= interval.end {
                h.0[i] += 1;
                break;
            }
        }
    }

    // mergeV1 is used to migrate data usage cache from sizeHistogramV1 to
    // sizeHistogram
    pub fn mergeV1(&mut self, v: &sizeHistogramV1) {
        let h = self;
        let (mut oidx, mut nidx): (usize, usize) = (0, 0);
        while oidx < v.0.len() {
            let (intOld, intNew) = (&ObjectsHistogramIntervalsV1[oidx], &ObjectsHistogramIntervals[nidx]);
            // skip intervals that aren't common to both histograms
            if intOld.start != intNew.start || intOld.end != intNew.end {
                nidx += 1;
                continue;
            }
            h.0[nidx] += v.0[oidx];
            oidx += 1;
            nidx += 1;
        }
    }

    // toMap returns the map to a map[string]uint64.
    pub fn toMap(&self) -> HashMap<String, u64> {
        let h = self;
        let mut res: HashMap<String, u64> = HashMap::with_capacity(dataUsageBucketLen);
        let mut splCount: u64 = 0;
        for (i, count) in h.0.iter().copied().enumerate() {
            let szInt = &ObjectsHistogramIntervals[i];
            if units::KIB as i64 == szInt.start && szInt.end == units::MIB as i64 - 1 {
                // spl interval: [1024B, 1MiB)
                res.insert(szInt.name.to_string(), splCount);
            } else if units::KIB as i64 <= szInt.start && szInt.end <= units::MIB as i64 - 1 {
                // intervals that fall within the spl interval above; they
                // appear earlier in this array of intervals, see
                // ObjectsHistogramIntervals
                splCount += count;
                // fallthrough
                res.insert(szInt.name.to_string(), count);
            } else {
                res.insert(szInt.name.to_string(), count);
            }
        }
        res
    }
}

impl versionsHistogram {
    // add a version count to the histogram.
    pub fn add(&mut self, versions: u64) {
        let h = self;
        // Fetch the histogram interval corresponding
        // to the passed object size.
        for (i, interval) in ObjectsVersionCountIntervals.iter().enumerate() {
            if versions >= interval.start as u64 && versions <= interval.end as u64 {
                h.0[i] += 1;
                break;
            }
        }
    }

    // toMap returns the map to a map[string]uint64.
    pub fn toMap(&self) -> HashMap<String, u64> {
        let h = self;
        let mut res: HashMap<String, u64> = HashMap::with_capacity(dataUsageVersionLen);
        for (i, count) in h.0.iter().copied().enumerate() {
            res.insert(ObjectsVersionCountIntervals[i].name.to_string(), count);
        }
        res
    }
}

impl dataUsageCache {
    // sizeRecursive returns the path as a flattened entry.
    pub fn sizeRecursive(&self, path: &str) -> Option<dataUsageEntry> {
        let root = self.find(path);
        if root.is_none() || root.as_ref().unwrap().Children.len() == 0 {
            return root;
        }
        let flat = self.flatten(root.unwrap());
        Some(flat)
    }

    // totalChildrenRec returns the total number of children recorded.
    pub fn totalChildrenRec(&self, path: &str) -> usize {
        let root = self.find(path);
        if root.is_none() || root.as_ref().unwrap().Children.len() == 0 {
            return 0;
        }
        let root = root.unwrap();
        let mut n = root.Children.len();
        for ch in root.Children.iter() {
            n += self.totalChildrenRec(ch);
        }
        n
    }

    // root returns the root of the cache.
    pub fn root(&self) -> Option<dataUsageEntry> {
        self.find(&self.Info.Name)
    }

    // rootHash returns the root of the cache.
    pub fn rootHash(&self) -> dataUsageHash {
        hashPath(&self.Info.Name)
    }

    // clone returns a copy of the cache with no references to the existing.
    pub fn clone_(&self) -> dataUsageCache {
        let mut clone = dataUsageCache {
            Info: self.Info.clone(),
            Cache: HashMap::with_capacity(self.Cache.len()),
        };
        for (k, v) in self.Cache.iter() {
            clone.Cache.insert(k.clone(), v.clone_());
        }
        clone
    }

    // merge root of other into d.
    // children of root will be flattened before being merged.
    // Last update time will be set to the last updated.
    pub fn merge(&mut self, other: dataUsageCache) {
        let d = self;
        let mut existingRoot = d.root();
        let otherRoot = other.root();
        if existingRoot.is_none() && otherRoot.is_none() {
            return;
        }
        if otherRoot.is_none() {
            return;
        }
        let otherRoot = otherRoot.unwrap();
        if existingRoot.is_none() {
            *d = other.clone_();
            return;
        }
        if other.Info.LastUpdate > d.Info.LastUpdate {
            d.Info.LastUpdate = other.Info.LastUpdate;
        }
        existingRoot.as_mut().unwrap().merge(otherRoot.clone());
        let eHash = d.rootHash();
        for key in otherRoot.Children.iter() {
            let entry = other.Cache.get(key).cloned().unwrap_or_default();
            let flat = other.flatten(entry);
            let mut existing = d.Cache.get(key).cloned().unwrap_or_default();
            // If not found, merging simply adds.
            existing.merge(flat);
            d.replaceHashed(&dataUsageHash(key.clone()), Some(&eHash), existing);
        }
    }
}

// dataUsageCacheVer indicates the cache version.
// Bumping the cache version will drop data from previous versions
// and write new data with the new version.
pub const dataUsageCacheVerCurrent: u8 = 8;
pub const dataUsageCacheVerV9: u8 = 9; // Retired access-tier cache; only adds the ignored "hts" entry key.
pub const dataUsageCacheVerV7: u8 = 7;
pub const dataUsageCacheVerV6: u8 = 6;
pub const dataUsageCacheVerV5: u8 = 5;
pub const dataUsageCacheVerV4: u8 = 4;
pub const dataUsageCacheVerV3: u8 = 3;
pub const dataUsageCacheVerV2: u8 = 2;
pub const dataUsageCacheVerV1: u8 = 1;
