use s3lite_time::Timestamp;
use crate::prelude::*;
use std::io::{Read, Write};
use s3lite_kernel::domain::kernel::pathx;
use super::*;

impl DataUsageCache {
    // serialize the contents of the cache.
    pub fn serialize_to(&self, destination: &mut dyn Write) -> Result<()> {
        // Add version and compress.
        destination.write_all(&[DATA_USAGE_CACHE_VER_CURRENT])?;
        // TODO(port): zstd.WithEncoderLevel(SpeedFastest), WithWindowSize(1<<20), WithEncoderConcurrency(2)
        let mut enc = zstd::stream::write::Encoder::new(destination, 1)?;
        // d.EncodeMsg(mEnc): same bytes as MarshalMsg
        enc.write_all(&self.marshal_msg(Vec::new())?)?;
        enc.flush()?;
        enc.finish()?;
        Ok(())
    }

    // deserialize the supplied byte slice into the cache.
    pub fn deserialize(&mut self, reader: &mut dyn Read) -> Result<()> {
        // a damaged cache is a failed load (the loader retries, falls back to the backup and finally starts
        // empty), never a panic
        msgp::decode_guard("dataUsageCache", || self.deserialize_unguarded(reader))
    }

    fn deserialize_unguarded(&mut self, reader: &mut dyn Read) -> Result<()> {
        let mut version_byte = [0u8; 1];
        let n = reader.read(&mut version_byte[..]).unwrap_or(0);
        if n != 1 {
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
    let mut dec = zstd::stream::read::Decoder::new(reader)?;
    let mut raw = Vec::new();
    dec.read_to_end(&mut raw)?;
    Ok(raw)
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

// Trim this from start+end of hashes.
pub static HASH_PATH_CUT_SET: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    // func init()
    let mut cutset = DATA_USAGE_ROOT.to_string();
    if DATA_USAGE_ROOT != std::path::MAIN_SEPARATOR.to_string() {
        cutset = format!("{}{}", DATA_USAGE_ROOT, std::path::MAIN_SEPARATOR);
    }
    cutset
});

// hashPath calculates a hash of the provided string.
pub fn hash_path(data: &str) -> DataUsageHash {
    let mut data = data.to_string();
    if data != DATA_USAGE_ROOT {
        data = data.trim_matches(|character: char| HASH_PATH_CUT_SET.contains(character)).to_string();
    }
    DataUsageHash(pathx::clean(&data))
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
    // clone returns a clone.
    pub fn clone_(&self) -> CurrentScannerCycle {
        let mut z = self.clone();
        z.cycle_completed = Vec::with_capacity(self.cycle_completed.len());
        z.cycle_completed.extend(self.cycle_completed.iter().copied());
        z
    }

    pub fn msgsize(&self) -> usize {
        // upper bound estimate
        64 + self.cycle_completed.len() * 16
    }
}
