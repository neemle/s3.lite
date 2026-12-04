//! DOS-83 M2.4: decoders of untrusted input degrade to an error. Every msgp decoder of the port gets (a) its own
//! valid encoding with single bytes replaced by the values that make a reader allocate or loop (huge counts,
//! nil, bin/str/ext markers), (b) every truncation, (c) pseudo random bytes. A panic fails the test and names
//! the type; an allocation abort would end the process (that is the failure mode the count checks prevent).
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ports::cmd::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// `marshal_msg` is infallible for the data usage types and returns a `Result` for the others: the macro below takes both.
trait IntoResult {
    fn into_result(self) -> anyhow::Result<Vec<u8>>;
}
impl IntoResult for Vec<u8> {
    fn into_result(self) -> anyhow::Result<Vec<u8>> {
        Ok(self)
    }
}
impl IntoResult for anyhow::Result<Vec<u8>> {
    fn into_result(self) -> anyhow::Result<Vec<u8>> {
        self
    }
}

fn lcg(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *seed >> 33
}

const MARKERS: [u8; 14] = [0x00, 0x7f, 0x80, 0x90, 0xc0, 0xc4, 0xc6, 0xd9, 0xdb, 0xdc, 0xdd, 0xde, 0xdf, 0xff];

fn fuzz_one<F: Fn(&[u8]) -> bool>(name: &str, valid: &[u8], dec: F, failures: &mut Vec<String>) {
    let mut run = |label: &str, buffer: &[u8]| {
        if catch_unwind(AssertUnwindSafe(|| dec(buffer))).is_err() {
            failures.push(format!("{}: panic on {} ({} bytes)", name, label, buffer.len()));
            return false;
        }
        true
    };
    for cut in 0..valid.len().min(512) {
        if !run("truncation", &valid[..cut]) {
            return;
        }
    }
    for pos in 0..valid.len().min(96) {
        for marker in MARKERS {
            let mut second = valid.to_vec();
            second[pos] = marker;
            if !run("marker replacement", &second) {
                return;
            }
        }
    }
    let mut seed = 0x1234_5678_9abc_def0u64 ^ name.len() as u64;
    for _ in 0..150 {
        let n = (lcg(&mut seed) % 40) as usize;
        let second: Vec<u8> = (0..n).map(|_| (lcg(&mut seed) & 0xff) as u8).collect();
        if !run("random bytes", &second) {
            return;
        }
    }
}

macro_rules! fuzz_types {
    ($failures:ident, $encode:ident; $($t:ty),* $(,)?) => {{
        let mut n = 0;
        $(
            {
                let valid = <$t>::default().$encode(Vec::new()).into_result().unwrap();
                fuzz_one(stringify!($t), &valid, |input| { let mut decoded = <$t>::default(); let _ = decoded.unmarshal_msg(input); true }, &mut $failures);
                n += 1;
            }
        )*
        n
    }};
}

#[test]
fn decoders_do_not_panic_on_damaged_input() {
    let mut failures: Vec<String> = Vec::new();
    // the pool and rebalance state encodes into memory and returns the bytes under the name `encode_msg`
    let n = fuzz_types!(failures, encode_msg; PoolMeta, PoolStatus, RebalanceMeta, RebalanceStats) + fuzz_types!(failures, marshal_msg;
        BucketMetadata, BucketInfo, BucketOptions, DiskInfo, FileInfo, FileInfoVersions, RawFileInfo, VolInfo, ReadPartsReq,
        ReadPartsResp, CheckPartsResp, DeleteBulkReq, DeleteVersionsErrsResp, StatInfo, RenameDataResp, UpdateMetadataOpts,
        ObjectInfo, ListObjectsInfo, ListObjectsV2Info, ListMultipartsInfo, ListPartsInfo, MultipartInfo, PartInfo,
        HealingTracker, BatchJobRequest, BatchJobInfo, MRFReplicateEntries, MRFReplicateEntry, ReplicationState,
        ResyncTargetsInfo, TargetReplicationResyncStatus, SiteResyncStatus,
        LockRequesterInfo, ListPathOptions, WalkDirOptions, WalkOptions, DataUsageCache, DataUsageEntry,
        DataUsageCacheInfo, AllTierStats, ObjectPartInfo, ErasureInfo, ChecksumInfo, XlMetaV1Object, XlMetaV2Object,
        XlMetaV2Version, XlMetaV2DeleteMarker, XlMetaV2VersionHeader, BucketReplicationStat, BucketReplicationStats,
        BucketStats, BucketStatsMap, SRMetric, SRMetricsSummary, MetricDescription, MetricV2, MetricsGroupV2,
        MetricsGroupOpts,
    );
    // legacy usage caches have a decoder only
    for (name, dec) in [
        ("dataUsageCacheV2", Box::new(|second: &[u8]| DataUsageCacheV2::default().unmarshal_msg(second).is_ok()) as Box<dyn Fn(&[u8]) -> bool>),
        ("dataUsageCacheV7", Box::new(|second: &[u8]| DataUsageCacheV7::default().unmarshal_msg(second).is_ok())),
    ] {
        fuzz_one(name, &[0x82, 0xa4, b'I', b'n', b'f', b'o', 0x80, 0xa5, b'C', b'a', b'c', b'h', b'e', 0x80], &*dec, &mut failures);
    }
    let _ = n;
    // the free-function codecs of the aliased types
    fuzz_one("VolsInfo", &[0x91, 0x93, 0xa1, b'a', 0xc0, 0xc0], |second| { let mut value: VolsInfo = Vec::new(); let _ = vols_info_unmarshal_msg(&mut value, second); true }, &mut failures);
    fuzz_one("rstats", &[0x91, 0xc0], |second| { let mut value: Rstats = Vec::new(); let _ = rstats_unmarshal_msg(&mut value, second); true }, &mut failures);
    fuzz_one("localLockMap", &[0x81, 0xa1, b'k', 0x90], |second| { let mut value: LocalLockMap = Default::default(); let _ = local_lock_map_unmarshal_msg(&mut value, second); true }, &mut failures);
    assert!(failures.is_empty(), "decoders that panic on damaged input:\n{}", failures.join("\n"));
}
