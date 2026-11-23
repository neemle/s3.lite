use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::io::{Read, Write};
use s3lite_kernel::domain::kernel::pathx;
use crate::reloc::usage_cache::msgp;
use crate::reloc::usage_cache::part_00_vocabulary::DATA_USAGE_ROOT;
use crate::reloc::usage_cache::part_01_data_usage_hash::{
    DataUsageCache, DataUsageCacheV2, DataUsageCacheV3, DataUsageCacheV4, DataUsageCacheV5,
    DataUsageCacheV6, DataUsageCacheV7, DataUsageEntry, DataUsageHash, SizeHistogram,
};
use crate::reloc::usage_cache::part_03_impl_size_histogram::{
    DATA_USAGE_CACHE_VER_CURRENT, DATA_USAGE_CACHE_VER_V1, DATA_USAGE_CACHE_VER_V2,
    DATA_USAGE_CACHE_VER_V3, DATA_USAGE_CACHE_VER_V4, DATA_USAGE_CACHE_VER_V5,
    DATA_USAGE_CACHE_VER_V6, DATA_USAGE_CACHE_VER_V7, DATA_USAGE_CACHE_VER_V9,
};

impl DataUsageCache {
    // serialize the contents of the cache.
    pub fn serialize_to(&self, destination: &mut dyn Write) -> Result<()> {
        // Add version and compress.
        destination.write_all(&[DATA_USAGE_CACHE_VER_CURRENT])?;
        // TODO(port): zstd.WithEncoderLevel(SpeedFastest), WithWindowSize(1<<20), WithEncoderConcurrency(2)
        // d.EncodeMsg(mEnc): same bytes as MarshalMsg
        Ok(zstd::stream::copy_encode(&self.marshal_msg(Vec::new())[..], destination, 1)?)
    }

    // deserialize the supplied byte slice into the cache.
    pub fn deserialize(&mut self, reader: &mut dyn Read) -> Result<()> {
        // a damaged cache is a failed load (the loader retries, falls back to the backup and finally starts
        // empty), never a panic
        msgp::decode_guard("dataUsageCache", || self.deserialize_unguarded(reader))
    }

    fn deserialize_unguarded(&mut self, reader: &mut dyn Read) -> Result<()> {
        let mut version_byte = [0u8; 1];
        if reader.read(&mut version_byte[..]).unwrap_or(0) != 1 {
            return Err(anyhow!("unexpected EOF"));
        }
        let ver = version_byte[0];
        match ver {
            DATA_USAGE_CACHE_VER_V1 => Err(anyhow!("cache version deprecated (will autoupdate)")),
            DATA_USAGE_CACHE_VER_V2 => self.load_legacy::<DataUsageCacheV2>(reader),
            DATA_USAGE_CACHE_VER_V3 => self.load_legacy::<DataUsageCacheV3>(reader),
            DATA_USAGE_CACHE_VER_V4 => self.load_legacy::<DataUsageCacheV4>(reader),
            DATA_USAGE_CACHE_VER_V5 => self.load_legacy::<DataUsageCacheV5>(reader),
            DATA_USAGE_CACHE_VER_V6 => self.load_legacy::<DataUsageCacheV6>(reader),
            DATA_USAGE_CACHE_VER_V7 => self.load_legacy::<DataUsageCacheV7>(reader),
            DATA_USAGE_CACHE_VER_CURRENT | DATA_USAGE_CACHE_VER_V9 => {
                // d.DecodeMsg(msgp.NewReader(dec))
                let raw = read_zstd_payload(reader)?;
                self.unmarshal_msg(&raw)?;
                Ok(())
            }
            _ => Err(anyhow!("dataUsageCache: unknown version: {}", ver)),
        }
    }

    // loadLegacy decodes a cache file of an older version and migrates its entries to the current layout.
    fn load_legacy<C: LegacyUsageCache>(&mut self, reader: &mut dyn Read) -> Result<()> {
        let raw = read_zstd_payload(reader)?;
        let mut dold = C::default();
        dold.decode(&raw)?; // dold.DecodeMsg(msgp.NewReader(dec))
        dold.upgrade(self);
        Ok(())
    }
}

// readZstdPayload returns the decompressed rest of the cache file.
fn read_zstd_payload(reader: &mut dyn Read) -> Result<Vec<u8>> {
    // Zstd compressed.
    Ok(zstd::stream::decode_all(reader)?)
}

// LegacyUsageCache - a cache file layout of an older version (decode only), migrated to the current dataUsageCache.
trait LegacyUsageCache: Default {
    fn decode(&mut self, raw: &[u8]) -> Result<()>;
    // upgrade replaces `d.Info` and `d.Cache` with the migrated content.
    fn upgrade(&self, destination: &mut DataUsageCache);
}

// V2..V5 entries only carry sizes, the histogram and the children: Compacted is derived (a childless entry other than
// the root was compacted).
macro_rules! legacy_cache_without_compacted_flag {
    ($($cache:ident),* $(,)?) => {
        $(
            impl LegacyUsageCache for $cache {
                fn decode(&mut self, raw: &[u8]) -> Result<()> {
                    self.unmarshal_msg(raw)?;
                    Ok(())
                }

                fn upgrade(&self, destination: &mut DataUsageCache) {
                    destination.info = self.info.clone();
                    destination.cache = HashMap::with_capacity(self.cache.len());
                    for (k, value) in self.cache.iter() {
                        let mut due = DataUsageEntry {
                            size: value.size,
                            objects: value.objects,
                            obj_sizes: value.obj_sizes.clone(),
                            children: value.children.clone(),
                            ..Default::default()
                        };
                        due.compacted = due.children.len() == 0 && *k != destination.info.name;

                        destination.cache.insert(k.clone(), due);
                    }
                }
            }
        )*
    };
}

legacy_cache_without_compacted_flag!(DataUsageCacheV2, DataUsageCacheV3, DataUsageCacheV4, DataUsageCacheV5);

impl LegacyUsageCache for DataUsageCacheV6 {
    fn decode(&mut self, raw: &[u8]) -> Result<()> {
        self.unmarshal_msg(raw)?;
        Ok(())
    }

    fn upgrade(&self, destination: &mut DataUsageCache) {
        destination.info = self.info.clone();
        destination.cache = HashMap::with_capacity(self.cache.len());
        for (k, value) in self.cache.iter() {
            let due = DataUsageEntry {
                children: value.children.clone(),
                size: value.size,
                objects: value.objects,
                versions: value.versions,
                obj_sizes: value.obj_sizes.clone(),
                compacted: value.compacted,
                ..Default::default()
            };
            destination.cache.insert(k.clone(), due);
        }
    }
}

impl LegacyUsageCache for DataUsageCacheV7 {
    fn decode(&mut self, raw: &[u8]) -> Result<()> {
        self.unmarshal_msg(raw)?;
        Ok(())
    }

    fn upgrade(&self, destination: &mut DataUsageCache) {
        destination.info = self.info.clone();
        destination.cache = HashMap::with_capacity(self.cache.len());
        for (k, value) in self.cache.iter() {
            let mut sz_hist = SizeHistogram::default();
            sz_hist.merge_v1(&value.obj_sizes);
            destination.cache.insert(
                k.clone(),
                DataUsageEntry {
                    children: value.children.clone(),
                    size: value.size,
                    objects: value.objects,
                    versions: value.versions,
                    obj_sizes: sz_hist,
                    compacted: value.compacted,
                    ..Default::default()
                },
            );
        }
    }
}

// hashPath calculates a hash of the provided string: the root stays the root, any other path loses the slashes at its
// start and end.
pub fn hash_path(data: &str) -> DataUsageHash {
    let trimmed = if data == DATA_USAGE_ROOT { data } else { data.trim_matches('/') };
    DataUsageHash(pathx::clean(trimmed))
}

//msgp:ignore dataUsageHashMap
// map[string]struct{} -> HashSet<String>; serde serializes it as a sequence of strings,
// which matches the hand written msgp array encoding (DecodeMsg/EncodeMsg/MarshalMsg/UnmarshalMsg/Msgsize).
pub type DataUsageHashMap = HashSet<String>;

//msgp:encode ignore currentScannerCycle
//msgp:decode ignore currentScannerCycle

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "currentScannerCycle")]
pub struct CurrentScannerCycle {
    pub current: u64,
    pub next: u64,
    pub started: Timestamp,
    #[serde(rename = "cycleCompleted")]
    pub cycle_completed: Vec<Timestamp>,
}

impl CurrentScannerCycle {

    pub fn msgsize(&self) -> usize {
        // upper bound estimate
        64 + self.cycle_completed.len() * 16
    }
}
