use crate::prelude::*;
use std::io::{Read, Write};
use chrono::{DateTime, Utc};
use rand::Rng;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;
use tokio::sync::mpsc;
use s3lite_madmin as madmin;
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
        let d = self;
        let mut b = [0u8; 1];
        let n = r.read(&mut b[..]).unwrap_or(0);
        if n != 1 {
            return Err(anyhow!("unexpected EOF"));
        }
        let ver = b[0];
        match ver {
            dataUsageCacheVerV1 => {
                return Err(anyhow!("cache version deprecated (will autoupdate)"));
            }
            dataUsageCacheVerV2 => {
                // Zstd compressed.
                let mut dec = zstd::stream::read::Decoder::new(r)?;

                let mut raw = Vec::new();
                dec.read_to_end(&mut raw)?;
                let mut dold = dataUsageCacheV2::default();
                dold.UnmarshalMsg(&raw)?; // dold.DecodeMsg(msgp.NewReader(dec))
                d.Info = dold.Info.clone();
                d.Cache = HashMap::with_capacity(dold.Cache.len());
                for (k, v) in dold.Cache.iter() {
                    d.Cache.insert(
                        k.clone(),
                        dataUsageEntry {
                            Size: v.Size,
                            Objects: v.Objects,
                            ObjSizes: v.ObjSizes.clone(),
                            Children: v.Children.clone(),
                            Compacted: v.Children.len() == 0 && *k != d.Info.Name,
                            ..Default::default()
                        },
                    );
                }
                return Ok(());
            }
            dataUsageCacheVerV3 => {
                // Zstd compressed.
                let mut dec = zstd::stream::read::Decoder::new(r)?;
                let mut raw = Vec::new();
                dec.read_to_end(&mut raw)?;
                let mut dold = dataUsageCacheV3::default();
                dold.UnmarshalMsg(&raw)?; // dold.DecodeMsg(msgp.NewReader(dec))
                d.Info = dold.Info.clone();
                d.Cache = HashMap::with_capacity(dold.Cache.len());
                for (k, v) in dold.Cache.iter() {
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
                return Ok(());
            }
            dataUsageCacheVerV4 => {
                // Zstd compressed.
                let mut dec = zstd::stream::read::Decoder::new(r)?;
                let mut raw = Vec::new();
                dec.read_to_end(&mut raw)?;
                let mut dold = dataUsageCacheV4::default();
                dold.UnmarshalMsg(&raw)?; // dold.DecodeMsg(msgp.NewReader(dec))
                d.Info = dold.Info.clone();
                d.Cache = HashMap::with_capacity(dold.Cache.len());
                for (k, v) in dold.Cache.iter() {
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
                return Ok(());
            }
            dataUsageCacheVerV5 => {
                // Zstd compressed.
                let mut dec = zstd::stream::read::Decoder::new(r)?;
                let mut raw = Vec::new();
                dec.read_to_end(&mut raw)?;
                let mut dold = dataUsageCacheV5::default();
                dold.UnmarshalMsg(&raw)?; // dold.DecodeMsg(msgp.NewReader(dec))
                d.Info = dold.Info.clone();
                d.Cache = HashMap::with_capacity(dold.Cache.len());
                for (k, v) in dold.Cache.iter() {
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
                return Ok(());
            }
            dataUsageCacheVerV6 => {
                // Zstd compressed.
                let mut dec = zstd::stream::read::Decoder::new(r)?;
                let mut raw = Vec::new();
                dec.read_to_end(&mut raw)?;
                let mut dold = dataUsageCacheV6::default();
                dold.UnmarshalMsg(&raw)?; // dold.DecodeMsg(msgp.NewReader(dec))
                d.Info = dold.Info.clone();
                d.Cache = HashMap::with_capacity(dold.Cache.len());
                for (k, v) in dold.Cache.iter() {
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
                return Ok(());
            }
            dataUsageCacheVerV7 => {
                // Zstd compressed.
                let mut dec = zstd::stream::read::Decoder::new(r)?;
                let mut raw = Vec::new();
                dec.read_to_end(&mut raw)?;
                let mut dold = dataUsageCacheV7::default();
                dold.UnmarshalMsg(&raw)?; // dold.DecodeMsg(msgp.NewReader(dec))
                d.Info = dold.Info.clone();
                d.Cache = HashMap::with_capacity(dold.Cache.len());
                for (k, v) in dold.Cache.iter() {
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

                return Ok(());
            }
            dataUsageCacheVerCurrent | dataUsageCacheVerV9 => {
                // Zstd compressed.
                let mut dec = zstd::stream::read::Decoder::new(r)?;
                // d.DecodeMsg(msgp.NewReader(dec))
                let mut raw = Vec::new();
                dec.read_to_end(&mut raw)?;
                d.UnmarshalMsg(&raw)?;
                return Ok(());
            }
            _ => {
                return Err(anyhow!("dataUsageCache: unknown version: {}", ver));
            }
        }
    }
}

// Trim this from start+end of hashes.
pub static hashPathCutSet: once_cell::sync::Lazy<String> = once_cell::sync::Lazy::new(|| {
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
    pub started: s3lite_kernel::domain::kernel::gotime::Time,
    pub cycleCompleted: Vec<s3lite_kernel::domain::kernel::gotime::Time>,
}

impl currentScannerCycle {
    // clone returns a clone.
    pub fn clone_(&self) -> currentScannerCycle {
        let mut z = self.clone();
        z.cycleCompleted = Vec::with_capacity(self.cycleCompleted.len());
        z.cycleCompleted.extend(self.cycleCompleted.iter().cloned());
        z
    }

    pub fn Msgsize(&self) -> usize {
        // upper bound estimate
        64 + self.cycleCompleted.len() * 16
    }
}
