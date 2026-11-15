use crate::prelude::*;
use std::io::{Read, Write};
use chrono::{DateTime, Utc};
use rand::Rng;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;
use tokio::sync::mpsc;
use s3lite_madmin as madmin;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use super::*;

 // Go stdlib errors: Is / Join
 // Go path: Clean
 // github.com/dustin/go-humanize


//msgp:clearomitted

//go:generate msgp -file $GOFILE -unexported

// dataUsageHash is the hash type used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct dataUsageHash(pub String);

// sizeHistogramV1 is size histogram V1, which has fewer intervals esp. between
// 1024B and 1MiB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct sizeHistogramV1(pub [u64; dataUsageBucketLenV1]);

// sizeHistogram is a size histogram.
// TODO(port): serde only supports arrays up to 32 elements; check dataUsageBucketLen
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct sizeHistogram(pub [u64; dataUsageBucketLen]);

// versionsHistogram is a histogram of number of versions in an object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct versionsHistogram(pub [u64; dataUsageVersionLen]);

impl Default for sizeHistogramV1 {
    fn default() -> Self {
        sizeHistogramV1([0u64; dataUsageBucketLenV1])
    }
}
impl Default for sizeHistogram {
    fn default() -> Self {
        sizeHistogram([0u64; dataUsageBucketLen])
    }
}
impl Default for versionsHistogram {
    fn default() -> Self {
        versionsHistogram([0u64; dataUsageVersionLen])
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageEntry {
    #[serde(rename = "ch", default)]
    pub Children: dataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "sz", default)]
    pub Size: i64,
    #[serde(rename = "os", default)]
    pub Objects: u64,
    #[serde(rename = "vs", default)]
    pub Versions: u64, // Versions that are not delete markers.
    #[serde(rename = "dms", default)]
    pub DeleteMarkers: u64,
    #[serde(rename = "szs", default)]
    pub ObjSizes: sizeHistogram,
    #[serde(rename = "vh", default)]
    pub ObjVersions: versionsHistogram,
    #[serde(rename = "ats", default, skip_serializing_if = "Option::is_none")]
    pub AllTierStats: Option<Box<allTierStats>>,
    #[serde(rename = "c", default)]
    pub Compacted: bool,
}

// allTierStats is a collection of per-tier stats across all configured remote
// tiers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct allTierStats {
    #[serde(rename = "ts", alias = "Tiers", default)]
    pub Tiers: HashMap<String, tierStats>,
}

pub fn newAllTierStats() -> Box<allTierStats> {
    Box::new(allTierStats {
        Tiers: HashMap::new(),
    })
}

impl allTierStats {
    pub fn addSizes(&mut self, tiers: &HashMap<String, tierStats>) {
        for (tier, st) in tiers.iter() {
            let cur = self.Tiers.get(tier).cloned().unwrap_or_default();
            self.Tiers.insert(tier.clone(), cur.add(st.clone()));
        }
    }

    pub fn merge(&mut self, other: &allTierStats) {
        for (tier, st) in other.Tiers.iter() {
            let cur = self.Tiers.get(tier).cloned().unwrap_or_default();
            self.Tiers.insert(tier.clone(), cur.add(st.clone()));
        }
    }

    // clone: nil receiver handled by callers via Option
    pub fn clone_(&self) -> Box<allTierStats> {
        let mut dst = self.clone();
        dst.Tiers = HashMap::with_capacity(self.Tiers.len());
        for (k, v) in self.Tiers.iter() {
            dst.Tiers.insert(k.clone(), v.clone());
        }
        Box::new(dst)
    }

    pub fn populateStats(&self, stats: &mut HashMap<String, madmin::TierStats>) {
        // Update stats for tiers as they become available.
        for (tier, st) in self.Tiers.iter() {
            stats.insert(
                tier.clone(),
                madmin::TierStats {
                    TotalSize: st.TotalSize,
                    NumVersions: st.NumVersions as _,
                    NumObjects: st.NumObjects as _,
                    ..Default::default()
                },
            );
        }
    }
}

// tierStats holds per-tier stats of a remote tier.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct tierStats {
    #[serde(rename = "ts", alias = "TotalSize", default)]
    pub TotalSize: u64,
    #[serde(rename = "nv", alias = "NumVersions", default)]
    pub NumVersions: i64,
    #[serde(rename = "no", alias = "NumObjects", default)]
    pub NumObjects: i64,
}

impl tierStats {
    pub fn add(&self, u: tierStats) -> tierStats {
        tierStats {
            TotalSize: self.TotalSize + u.TotalSize,
            NumVersions: self.NumVersions + u.NumVersions,
            NumObjects: self.NumObjects + u.NumObjects,
        }
    }
}

//msgp:encode ignore dataUsageEntryV2 dataUsageEntryV3 dataUsageEntryV4 dataUsageEntryV5 dataUsageEntryV6 dataUsageEntryV7
//msgp:marshal ignore dataUsageEntryV2 dataUsageEntryV3 dataUsageEntryV4 dataUsageEntryV5 dataUsageEntryV6 dataUsageEntryV7

//msgp:tuple dataUsageEntryV2
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageEntryV2 {
    // These fields do no include any children.
    pub Size: i64,
    pub Objects: u64,
    pub ObjSizes: sizeHistogram,
    pub Children: dataUsageHashMap,
}

//msgp:tuple dataUsageEntryV3
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageEntryV3 {
    // These fields do no include any children.
    pub Size: i64,
    pub Objects: u64,
    pub ObjSizes: sizeHistogram,
    pub Children: dataUsageHashMap,
}

//msgp:tuple dataUsageEntryV4
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageEntryV4 {
    pub Children: dataUsageHashMap,
    // These fields do no include any children.
    pub Size: i64,
    pub Objects: u64,
    pub ObjSizes: sizeHistogram,
}

//msgp:tuple dataUsageEntryV5
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageEntryV5 {
    pub Children: dataUsageHashMap,
    // These fields do no include any children.
    pub Size: i64,
    pub Objects: u64,
    pub Versions: u64, // Versions that are not delete markers.
    pub ObjSizes: sizeHistogram,
    pub Compacted: bool,
}

//msgp:tuple dataUsageEntryV6
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageEntryV6 {
    pub Children: dataUsageHashMap,
    // These fields do no include any children.
    pub Size: i64,
    pub Objects: u64,
    pub Versions: u64, // Versions that are not delete markers.
    pub ObjSizes: sizeHistogram,
    pub Compacted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageEntryV7 {
    #[serde(rename = "ch", default)]
    pub Children: dataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "sz", default)]
    pub Size: i64,
    #[serde(rename = "os", default)]
    pub Objects: u64,
    #[serde(rename = "vs", default)]
    pub Versions: u64, // Versions that are not delete markers.
    #[serde(rename = "dms", default)]
    pub DeleteMarkers: u64,
    #[serde(rename = "szs", default)]
    pub ObjSizes: sizeHistogramV1,
    #[serde(rename = "vh", default)]
    pub ObjVersions: versionsHistogram,
    #[serde(rename = "ats", default, skip_serializing_if = "Option::is_none")]
    pub AllTierStats: Option<Box<allTierStats>>,
    #[serde(rename = "c", default)]
    pub Compacted: bool,
}

// dataUsageCache contains a cache of data usage entries latest version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageCache {
    pub Info: dataUsageCacheInfo,
    pub Cache: HashMap<String, dataUsageEntry>,
}

//msgp:encode ignore dataUsageCacheV2 dataUsageCacheV3 dataUsageCacheV4 dataUsageCacheV5 dataUsageCacheV6 dataUsageCacheV7
//msgp:marshal ignore dataUsageCacheV2 dataUsageCacheV3 dataUsageCacheV4 dataUsageCacheV5 dataUsageCacheV6 dataUsageCacheV7

// dataUsageCacheV2 contains a cache of data usage entries version 2.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageCacheV2 {
    pub Info: dataUsageCacheInfo,
    pub Cache: HashMap<String, dataUsageEntryV2>,
}

// dataUsageCacheV3 contains a cache of data usage entries version 3.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageCacheV3 {
    pub Info: dataUsageCacheInfo,
    pub Cache: HashMap<String, dataUsageEntryV3>,
}

// dataUsageCacheV4 contains a cache of data usage entries version 4.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageCacheV4 {
    pub Info: dataUsageCacheInfo,
    pub Cache: HashMap<String, dataUsageEntryV4>,
}

// dataUsageCacheV5 contains a cache of data usage entries version 5.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageCacheV5 {
    pub Info: dataUsageCacheInfo,
    pub Cache: HashMap<String, dataUsageEntryV5>,
}

// dataUsageCacheV6 contains a cache of data usage entries version 6.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageCacheV6 {
    pub Info: dataUsageCacheInfo,
    pub Cache: HashMap<String, dataUsageEntryV6>,
}

// dataUsageCacheV7 contains a cache of data usage entries version 7.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageCacheV7 {
    pub Info: dataUsageCacheInfo,
    pub Cache: HashMap<String, dataUsageEntryV7>,
}

//msgp:ignore dataUsageEntryInfo
#[derive(Debug, Clone, Default)]
pub struct dataUsageEntryInfo {
    pub Name: String,
    pub Parent: String,
    pub Entry: dataUsageEntry,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct dataUsageCacheInfo {
    // Name of the bucket. Also root element.
    pub Name: String,
    pub NextCycle: u32,
    pub LastUpdate: s3lite_kernel::domain::kernel::gotime::Time,
    // indicates if the disk is being healed and scanner
    // should skip healing the disk
    pub SkipHealing: bool,

    // Active lifecycle, if any on the bucket
    #[serde(skip)]
    pub lifeCycle: Option<Arc<lifecycle::Lifecycle>>,

    // optional updates channel.
    // If set updates will be sent regularly to this channel.
    // Will not be closed when returned.
    #[serde(skip)]
    pub updates: Option<mpsc::Sender<dataUsageEntry>>,
    #[serde(skip)]
    pub replication: replicationConfig,
}

impl dataUsageEntry {
    pub fn addSizes(&mut self, summary: &sizeSummary) {
        let e = self;
        e.Size += summary.totalSize;
        e.Versions += summary.versions;
        e.DeleteMarkers += summary.deleteMarkers;
        e.ObjSizes.add(summary.totalSize);
        e.ObjVersions.add(summary.versions);

        if summary.tiers.len() != 0 {
            if e.AllTierStats.is_none() {
                e.AllTierStats = Some(newAllTierStats());
            }
            e.AllTierStats.as_mut().unwrap().addSizes(&summary.tiers);
        }
    }

    // merge other data usage entry into this, excluding children.
    pub fn merge(&mut self, other: dataUsageEntry) {
        let e = self;
        e.Objects += other.Objects;
        e.Versions += other.Versions;
        e.DeleteMarkers += other.DeleteMarkers;
        e.Size += other.Size;

        for (i, v) in other.ObjSizes.0.iter().enumerate() {
            e.ObjSizes.0[i] += *v;
        }

        for (i, v) in other.ObjVersions.0.iter().enumerate() {
            e.ObjVersions.0[i] += *v;
        }

        if other.AllTierStats.is_some() && other.AllTierStats.as_ref().unwrap().Tiers.len() != 0 {
            if e.AllTierStats.is_none() {
                e.AllTierStats = Some(newAllTierStats());
            }
            e.AllTierStats.as_mut().unwrap().merge(other.AllTierStats.as_ref().unwrap());
        }
    }
}

impl dataUsageHash {
    // mod returns true if the hash mod cycles == cycle.
    // If cycles is 0 false is always returned.
    // If cycles is 1 true is always returned (as expected).
    // (`mod` is a Rust keyword -> mod_)
    pub fn mod_(&self, cycle: u32, cycles: u32) -> bool {
        if cycles <= 1 {
            return cycles == 1;
        }
        (xxhash_rust::xxh64::xxh64(self.0.as_bytes(), 0) as u32) % cycles == cycle % cycles
    }

    // modAlt returns true if the hash mod cycles == cycle.
    // This is out of sync with mod.
    // If cycles is 0 false is always returned.
    // If cycles is 1 true is always returned (as expected).
    pub fn modAlt(&self, cycle: u32, cycles: u32) -> bool {
        if cycles <= 1 {
            return cycles == 1;
        }
        ((xxhash_rust::xxh64::xxh64(self.0.as_bytes(), 0) >> 32) as u32) % cycles == cycle % cycles
    }
}
