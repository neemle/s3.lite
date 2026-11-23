use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use tokio::sync::mpsc;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use crate::reloc::usage_cache::part_00_vocabulary::{
    DATA_USAGE_BUCKET_LEN, DATA_USAGE_BUCKET_LEN_V1, DATA_USAGE_VERSION_LEN, ReplicationConfig,
    SizeSummary,
};
use crate::reloc::usage_cache::part_04_impl_data_usage_cache::DataUsageHashMap;

 // Go stdlib errors: Is / Join
 // Go path: Clean
 // github.com/dustin/go-humanize


//msgp:clearomitted

//go:generate msgp -file $GOFILE -unexported

// dataUsageHash is the hash type used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename = "dataUsageHash")]
pub struct DataUsageHash(pub String);

// sizeHistogramV1 is size histogram V1, which has fewer intervals esp. between
// 1024B and 1MiB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "sizeHistogramV1")]
pub(crate) struct SizeHistogramV1(pub [u64; DATA_USAGE_BUCKET_LEN_V1]);

// sizeHistogram is a size histogram.
// TODO(port): serde only supports arrays up to 32 elements; check dataUsageBucketLen
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "sizeHistogram")]
pub struct SizeHistogram(pub [u64; DATA_USAGE_BUCKET_LEN]);

// versionsHistogram is a histogram of number of versions in an object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "versionsHistogram")]
pub struct VersionsHistogram(pub [u64; DATA_USAGE_VERSION_LEN]);

impl Default for SizeHistogramV1 {
    fn default() -> Self {
        SizeHistogramV1([0u64; DATA_USAGE_BUCKET_LEN_V1])
    }
}
impl Default for SizeHistogram {
    fn default() -> Self {
        SizeHistogram([0u64; DATA_USAGE_BUCKET_LEN])
    }
}
impl Default for VersionsHistogram {
    fn default() -> Self {
        VersionsHistogram([0u64; DATA_USAGE_VERSION_LEN])
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntry")]
pub struct DataUsageEntry {
    #[serde(rename = "ch", default)]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "sz", default)]
    pub size: i64,
    #[serde(rename = "os", default)]
    pub objects: u64,
    #[serde(rename = "vs", default)]
    pub versions: u64, // Versions that are not delete markers.
    #[serde(rename = "dms", default)]
    pub delete_markers: u64,
    #[serde(rename = "szs", default)]
    pub obj_sizes: SizeHistogram,
    #[serde(rename = "vh", default)]
    pub obj_versions: VersionsHistogram,
    #[serde(rename = "ats", default, skip_serializing_if = "Option::is_none")]
    pub all_tier_stats: Option<Box<AllTierStats>>,
    #[serde(rename = "c", default)]
    pub compacted: bool,
}

// allTierStats is a collection of per-tier stats across all configured remote
// tiers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "allTierStats")]
pub struct AllTierStats {
    #[serde(rename = "ts", alias = "Tiers", default)]
    pub tiers: HashMap<String, TierStats>,
}

pub fn new_all_tier_stats() -> Box<AllTierStats> {
    Box::new(AllTierStats {
        tiers: HashMap::new(),
    })
}

impl AllTierStats {
    pub fn add_sizes(&mut self, tiers: &HashMap<String, TierStats>) {
        for (tier, state) in tiers.iter() {
            let current = self.tiers.get(tier).cloned().unwrap_or_default();
            self.tiers.insert(tier.clone(), current.add(state.clone()));
        }
    }

    pub fn merge(&mut self, other: &AllTierStats) {
        for (tier, state) in other.tiers.iter() {
            let current = self.tiers.get(tier).cloned().unwrap_or_default();
            self.tiers.insert(tier.clone(), current.add(state.clone()));
        }
    }

    // clone: nil receiver handled by callers via Option
    pub fn clone_(&self) -> Box<AllTierStats> {
        let mut destination = self.clone();
        destination.tiers = HashMap::with_capacity(self.tiers.len());
        for (k, value) in self.tiers.iter() {
            destination.tiers.insert(k.clone(), value.clone());
        }
        Box::new(destination)
    }

    pub fn populate_stats(&self, stats: &mut HashMap<String, admin_types::TierStats>) {
        // Update stats for tiers as they become available.
        for (tier, state) in self.tiers.iter() {
            stats.insert(
                tier.clone(),
                admin_types::TierStats {
                    total_size: state.total_size,
                    num_versions: state.num_versions as _,
                    num_objects: state.num_objects as _,
                    ..Default::default()
                },
            );
        }
    }
}

// tierStats holds per-tier stats of a remote tier.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "tierStats")]
pub struct TierStats {
    #[serde(rename = "ts", alias = "TotalSize", default)]
    pub total_size: u64,
    #[serde(rename = "nv", alias = "NumVersions", default)]
    pub num_versions: i64,
    #[serde(rename = "no", alias = "NumObjects", default)]
    pub num_objects: i64,
}

impl TierStats {
    pub fn add(&self, other: TierStats) -> TierStats {
        TierStats {
            total_size: self.total_size + other.total_size,
            num_versions: self.num_versions + other.num_versions,
            num_objects: self.num_objects + other.num_objects,
        }
    }
}

//msgp:encode ignore dataUsageEntryV2 dataUsageEntryV3 dataUsageEntryV4 dataUsageEntryV5 dataUsageEntryV6 dataUsageEntryV7
//msgp:marshal ignore dataUsageEntryV2 dataUsageEntryV3 dataUsageEntryV4 dataUsageEntryV5 dataUsageEntryV6 dataUsageEntryV7

//msgp:tuple dataUsageEntryV2
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV2")]
pub struct DataUsageEntryV2 {
    // These fields do no include any children.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "Objects")]
    pub objects: u64,
    #[serde(rename = "ObjSizes")]
    pub obj_sizes: SizeHistogram,
    #[serde(rename = "Children")]
    pub children: DataUsageHashMap,
}

//msgp:tuple dataUsageEntryV3
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV3")]
pub(crate) struct DataUsageEntryV3 {
    // These fields do no include any children.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "Objects")]
    pub objects: u64,
    #[serde(rename = "ObjSizes")]
    pub obj_sizes: SizeHistogram,
    #[serde(rename = "Children")]
    pub children: DataUsageHashMap,
}

//msgp:tuple dataUsageEntryV4
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV4")]
pub struct DataUsageEntryV4 {
    #[serde(rename = "Children")]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "Objects")]
    pub objects: u64,
    #[serde(rename = "ObjSizes")]
    pub obj_sizes: SizeHistogram,
}

//msgp:tuple dataUsageEntryV5
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV5")]
pub(crate) struct DataUsageEntryV5 {
    #[serde(rename = "Children")]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "Objects")]
    pub objects: u64,
    #[serde(rename = "Versions")]
    pub versions: u64, // Versions that are not delete markers.
    #[serde(rename = "ObjSizes")]
    pub obj_sizes: SizeHistogram,
    #[serde(rename = "Compacted")]
    pub compacted: bool,
}

//msgp:tuple dataUsageEntryV6
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV6")]
pub(crate) struct DataUsageEntryV6 {
    #[serde(rename = "Children")]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "Objects")]
    pub objects: u64,
    #[serde(rename = "Versions")]
    pub versions: u64, // Versions that are not delete markers.
    #[serde(rename = "ObjSizes")]
    pub obj_sizes: SizeHistogram,
    #[serde(rename = "Compacted")]
    pub compacted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageEntryV7")]
pub(crate) struct DataUsageEntryV7 {
    #[serde(rename = "ch", default)]
    pub children: DataUsageHashMap,
    // These fields do no include any children.
    #[serde(rename = "sz", default)]
    pub size: i64,
    #[serde(rename = "os", default)]
    pub objects: u64,
    #[serde(rename = "vs", default)]
    pub versions: u64, // Versions that are not delete markers.
    // The delete markers, the versions histogram and the tier statistics of version 7 are not migrated: the scanner
    // counts them again in its next cycle.
    #[serde(rename = "szs", default)]
    pub obj_sizes: SizeHistogramV1,
    #[serde(rename = "c", default)]
    pub compacted: bool,
}

// dataUsageCache contains a cache of data usage entries latest version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCache")]
pub struct DataUsageCache {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntry>,
}

//msgp:encode ignore dataUsageCacheV2 dataUsageCacheV3 dataUsageCacheV4 dataUsageCacheV5 dataUsageCacheV6 dataUsageCacheV7
//msgp:marshal ignore dataUsageCacheV2 dataUsageCacheV3 dataUsageCacheV4 dataUsageCacheV5 dataUsageCacheV6 dataUsageCacheV7

// dataUsageCacheV2 contains a cache of data usage entries version 2.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV2")]
pub struct DataUsageCacheV2 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV2>,
}

// dataUsageCacheV3 contains a cache of data usage entries version 3.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV3")]
pub(crate) struct DataUsageCacheV3 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV3>,
}

// dataUsageCacheV4 contains a cache of data usage entries version 4.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV4")]
pub(crate) struct DataUsageCacheV4 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV4>,
}

// dataUsageCacheV5 contains a cache of data usage entries version 5.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV5")]
pub(crate) struct DataUsageCacheV5 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV5>,
}

// dataUsageCacheV6 contains a cache of data usage entries version 6.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV6")]
pub(crate) struct DataUsageCacheV6 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub cache: HashMap<String, DataUsageEntryV6>,
}

// dataUsageCacheV7 contains a cache of data usage entries version 7.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheV7")]
pub struct DataUsageCacheV7 {
    #[serde(rename = "Info")]
    pub info: DataUsageCacheInfo,
    #[serde(rename = "Cache")]
    pub(crate) cache: HashMap<String, DataUsageEntryV7>,
}

//msgp:ignore dataUsageEntryInfo
#[derive(Debug, Clone, Default)]
pub struct DataUsageEntryInfo {
    pub name: String,
    pub parent: String,
    pub entry: DataUsageEntry,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "dataUsageCacheInfo")]
pub struct DataUsageCacheInfo {
    // Name of the bucket. Also root element.
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "NextCycle")]
    pub next_cycle: u32,
    #[serde(rename = "LastUpdate")]
    pub last_update: Timestamp,
    // indicates if the disk is being healed and scanner
    // should skip healing the disk
    #[serde(rename = "SkipHealing")]
    pub skip_healing: bool,

    // Active lifecycle, if any on the bucket
    #[serde(skip)]
    pub life_cycle: Option<Arc<lifecycle::Lifecycle>>,

    // optional updates channel.
    // If set updates will be sent regularly to this channel.
    // Will not be closed when returned.
    #[serde(skip)]
    pub updates: Option<mpsc::Sender<DataUsageEntry>>,
    #[serde(skip)]
    pub replication: ReplicationConfig,
}

impl DataUsageEntry {
    pub fn add_sizes(&mut self, summary: &SizeSummary) {
        let data_usage_entry = self;
        data_usage_entry.size += summary.total_size;
        data_usage_entry.versions += summary.versions;
        data_usage_entry.delete_markers += summary.delete_markers;
        data_usage_entry.obj_sizes.add(summary.total_size);
        data_usage_entry.obj_versions.add(summary.versions);

        if summary.tiers.len() != 0 {
            if data_usage_entry.all_tier_stats.is_none() {
                data_usage_entry.all_tier_stats = Some(new_all_tier_stats());
            }
            data_usage_entry.all_tier_stats.as_mut().unwrap().add_sizes(&summary.tiers);
        }
    }

    // merge other data usage entry into this, excluding children.
    pub fn merge(&mut self, other: DataUsageEntry) {
        let data_usage_entry = self;
        data_usage_entry.objects += other.objects;
        data_usage_entry.versions += other.versions;
        data_usage_entry.delete_markers += other.delete_markers;
        data_usage_entry.size += other.size;

        for (i, value) in other.obj_sizes.0.iter().enumerate() {
            data_usage_entry.obj_sizes.0[i] += *value;
        }

        for (i, value) in other.obj_versions.0.iter().enumerate() {
            data_usage_entry.obj_versions.0[i] += *value;
        }

        if other.all_tier_stats.as_ref().is_some_and(|stats| stats.tiers.len() != 0) {
            if data_usage_entry.all_tier_stats.is_none() {
                data_usage_entry.all_tier_stats = Some(new_all_tier_stats());
            }
            data_usage_entry.all_tier_stats.as_mut().unwrap().merge(other.all_tier_stats.as_ref().unwrap());
        }
    }
}

impl DataUsageHash {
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
    pub fn mod_alt(&self, cycle: u32, cycles: u32) -> bool {
        if cycles <= 1 {
            return cycles == 1;
        }
        ((xxhash_rust::xxh64::xxh64(self.0.as_bytes(), 0) >> 32) as u32) % cycles == cycle % cycles
    }
}
