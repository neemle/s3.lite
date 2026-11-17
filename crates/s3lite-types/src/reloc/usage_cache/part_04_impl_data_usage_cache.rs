use s3lite_time::Timestamp;
use crate::prelude::*;
use std::io::{Read, Write};
use chrono::{DateTime, Utc};
use rand::RngExt;
use tokio_util::sync::CancellationToken;
use tokio::sync::mpsc;
use s3lite_admin_types as admin_types;
use s3lite_kernel::domain::kernel::pathx;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use super::*;

impl dataUsageCache {
    // serialize the contents of the cache.
    pub fn serializeTo(&self, dst: &mut dyn Write) -> Result<()> {
        // Add version and compress.
        dst.write_all(&[dataUsageCacheVerCurrent])?;
        // TODO(port): zstd.WithEncoderLevel(SpeedFastest), WithWindowSize(1<<20), WithEncoderConcurrency(2)
        let mut enc = zstd::stream::write::Encoder::new(dst, 1)?;
        // d.EncodeMsg(mEnc): same bytes as MarshalMsg
        enc.write_all(&self.MarshalMsg(Vec::new())?)?;
        enc.flush()?;
        enc.finish()?;
        Ok(())
    }

    // deserialize the supplied byte slice into the cache.
    pub fn deserialize(&mut self, r: &mut dyn Read) -> Result<()> {
        // a damaged cache is a failed load (the loader retries, falls back to the backup and finally starts
        // empty), never a panic
        msgp::DecodeGuard("dataUsageCache", || self.deserializeUnguarded(r))
    }

    fn deserializeUnguarded(&mut self, r: &mut dyn Read) -> Result<()> {
        let mut b = [0u8; 1];
        let n = r.read(&mut b[..]).unwrap_or(0);
        if n != 1 {
            return Err(anyhow!("unexpected EOF"));
        }
        let ver = b[0];
        match ver {
            dataUsageCacheVerV1 => Err(anyhow!("cache version deprecated (will autoupdate)")),
            dataUsageCacheVerV2 => self.loadLegacy::<dataUsageCacheV2>(r),
            dataUsageCacheVerV3 => self.loadLegacy::<dataUsageCacheV3>(r),
            dataUsageCacheVerV4 => self.loadLegacy::<dataUsageCacheV4>(r),
            dataUsageCacheVerV5 => self.loadLegacy::<dataUsageCacheV5>(r),
            dataUsageCacheVerV6 => self.loadLegacy::<dataUsageCacheV6>(r),
            dataUsageCacheVerV7 => self.loadLegacy::<dataUsageCacheV7>(r),
            dataUsageCacheVerCurrent | dataUsageCacheVerV9 => {
                // d.DecodeMsg(msgp.NewReader(dec))
                let raw = readZstdPayload(r)?;
                self.UnmarshalMsg(&raw)?;
                Ok(())
            }
            _ => Err(anyhow!("dataUsageCache: unknown version: {}", ver)),
        }
    }

    // loadLegacy decodes a cache file of an older version and migrates its entries to the current layout.
    fn loadLegacy<C: LegacyUsageCache>(&mut self, r: &mut dyn Read) -> Result<()> {
        let raw = readZstdPayload(r)?;
        let mut dold = C::default();
        dold.decode(&raw)?; // dold.DecodeMsg(msgp.NewReader(dec))
        dold.upgrade(self);
        Ok(())
    }
}

// readZstdPayload returns the decompressed rest of the cache file.
fn readZstdPayload(r: &mut dyn Read) -> Result<Vec<u8>> {
    // Zstd compressed.
    let mut dec = zstd::stream::read::Decoder::new(r)?;
    let mut raw = Vec::new();
    dec.read_to_end(&mut raw)?;
    Ok(raw)
}

// LegacyUsageCache - a cache file layout of an older version (decode only), migrated to the current dataUsageCache.
trait LegacyUsageCache: Default {
    fn decode(&mut self, raw: &[u8]) -> Result<()>;
    // upgrade replaces `d.Info` and `d.Cache` with the migrated content.
    fn upgrade(&self, d: &mut dataUsageCache);
}

// V2..V5 entries only carry sizes, the histogram and the children: Compacted is derived (a childless entry other than
// the root was compacted).
macro_rules! legacy_cache_without_compacted_flag {
    ($($cache:ident),* $(,)?) => {
        $(
            impl LegacyUsageCache for $cache {
                fn decode(&mut self, raw: &[u8]) -> Result<()> {
                    self.UnmarshalMsg(raw)?;
                    Ok(())
                }

                fn upgrade(&self, d: &mut dataUsageCache) {
                    d.Info = self.Info.clone();
                    d.Cache = HashMap::with_capacity(self.Cache.len());
                    for (k, v) in self.Cache.iter() {
                        let mut due = dataUsageEntry {
                            Size: v.Size,
                            Objects: v.Objects,
                            ObjSizes: v.ObjSizes.clone(),
                            Children: v.Children.clone(),
                            ..Default::default()
                        };
                        due.Compacted = due.Children.len() == 0 && *k != d.Info.Name;

                        d.Cache.insert(k.clone(), due);
                    }
                }
            }
        )*
    };
}

legacy_cache_without_compacted_flag!(dataUsageCacheV2, dataUsageCacheV3, dataUsageCacheV4, dataUsageCacheV5);

impl LegacyUsageCache for dataUsageCacheV6 {
    fn decode(&mut self, raw: &[u8]) -> Result<()> {
        self.UnmarshalMsg(raw)?;
        Ok(())
    }

    fn upgrade(&self, d: &mut dataUsageCache) {
        d.Info = self.Info.clone();
        d.Cache = HashMap::with_capacity(self.Cache.len());
        for (k, v) in self.Cache.iter() {
            let due = dataUsageEntry {
                Children: v.Children.clone(),
                Size: v.Size,
                Objects: v.Objects,
                Versions: v.Versions,
                ObjSizes: v.ObjSizes.clone(),
                Compacted: v.Compacted,
                ..Default::default()
            };
            d.Cache.insert(k.clone(), due);
        }
    }
}

impl LegacyUsageCache for dataUsageCacheV7 {
    fn decode(&mut self, raw: &[u8]) -> Result<()> {
        self.UnmarshalMsg(raw)?;
        Ok(())
    }

    fn upgrade(&self, d: &mut dataUsageCache) {
        d.Info = self.Info.clone();
        d.Cache = HashMap::with_capacity(self.Cache.len());
        for (k, v) in self.Cache.iter() {
            let mut szHist = sizeHistogram::default();
            szHist.mergeV1(&v.ObjSizes);
            d.Cache.insert(
                k.clone(),
                dataUsageEntry {
                    Children: v.Children.clone(),
                    Size: v.Size,
                    Objects: v.Objects,
                    Versions: v.Versions,
                    ObjSizes: szHist,
                    Compacted: v.Compacted,
                    ..Default::default()
                },
            );
        }
    }
}

// Trim this from start+end of hashes.
pub static hashPathCutSet: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    // func init()
    let mut cutset = dataUsageRoot.to_string();
    if dataUsageRoot != std::path::MAIN_SEPARATOR.to_string() {
        cutset = format!("{}{}", dataUsageRoot, std::path::MAIN_SEPARATOR);
    }
    cutset
});

// hashPath calculates a hash of the provided string.
pub fn hashPath(data: &str) -> dataUsageHash {
    let mut data = data.to_string();
    if data != dataUsageRoot {
        data = data.trim_matches(|c: char| hashPathCutSet.contains(c)).to_string();
    }
    dataUsageHash(pathx::clean(&data))
}

//msgp:ignore dataUsageHashMap
// map[string]struct{} -> HashSet<String>; serde serializes it as a sequence of strings,
// which matches the hand written msgp array encoding (DecodeMsg/EncodeMsg/MarshalMsg/UnmarshalMsg/Msgsize).
pub type dataUsageHashMap = HashSet<String>;

//msgp:encode ignore currentScannerCycle
//msgp:decode ignore currentScannerCycle

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct currentScannerCycle {
    pub current: u64,
    pub next: u64,
    pub started: Timestamp,
    pub cycleCompleted: Vec<Timestamp>,
}

impl currentScannerCycle {
    // clone returns a clone.
    pub fn clone_(&self) -> currentScannerCycle {
        let mut z = self.clone();
        z.cycleCompleted = Vec::with_capacity(self.cycleCompleted.len());
        z.cycleCompleted.extend(self.cycleCompleted.iter().copied());
        z
    }

    pub fn Msgsize(&self) -> usize {
        // upper bound estimate
        64 + self.cycleCompleted.len() * 16
    }
}
