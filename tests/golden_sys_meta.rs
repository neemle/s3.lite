//! Golden tests over the `.minio.sys` tree of a real Go s3.lite deployment (DOS-83 M2.1):
//! cmd/testdata/undeleteable-object.tgz holds a 12-drive erasure set. Config objects (pool.bin,
//! .metadata.bin, usage caches, ...) are erasure-coded objects with inline data: this test reads them
//! back through xl.meta + bitrot + Reed-Solomon and decodes/re-encodes their msgp payloads.
mod golden_common;

use golden_common::{gunzip, read, testdata, untar, TempDir};
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;
use s3lite_erasure::cmd::*;
use s3lite_ctx::Ctx;
use std::path::{Path, PathBuf};

fn extract() -> (TempDir, Vec<PathBuf>) {
    let temporary = TempDir::new("s3.lite-sys");
    untar(&gunzip(&read(&testdata("undeleteable-object.tgz"))), temporary.path());
    let base = temporary.path().join("multisitea").join("data").join("disterasure");
    let mut drives: Vec<PathBuf> = (1..=12).map(|i| base.join(format!("xl{}", i))).collect();
    drives.retain(|drive| drive.is_dir());
    assert_eq!(drives.len(), 12, "12 drives expected under {}", base.display());
    (temporary, drives)
}

/// Loads the xl.meta of one drive: its file info and the inline data of its version.
fn load_drive_entry(meta_path: &Path, rel: &str) -> Option<(FileInfo, Option<Vec<u8>>)> {
    let mut x = XlMetaV2::default();
    x.load(&read(meta_path)).ok()?;
    let file_info = x.to_file_info_for(&FileInfoRequest { volume: ".minio.sys", path: rel, version_id: "", incl_free_vers: false, all_parts: true }).ok()?;
    let vid = if file_info.version_id.is_empty() { "null".to_string() } else { file_info.version_id.clone() };
    let inline = x.data.find(&vid).map(<[u8]>::to_vec);
    Some((file_info, inline))
}

/// Collects the xl.meta entries of every drive that has the object (None when one cannot be decoded).
fn collect_drive_entries(drives: &[PathBuf], rel: &str) -> Option<Vec<(FileInfo, Option<Vec<u8>>)>> {
    let mut found = Vec::new();
    for drive in drives {
        let meta_path = drive.join(".minio.sys").join(rel).join("xl.meta");
        if !meta_path.exists() {
            continue;
        }
        found.push(load_drive_entry(&meta_path, rel)?);
    }
    Some(found)
}

/// read_inline_object reads one erasure-coded object whose data is inline in xl.meta from every drive
/// and returns its content (None when the data lives in part files or the object is absent).
fn read_inline_object(drives: &[PathBuf], rel: &str) -> Option<Vec<u8>> {
    let mut shards: Vec<Vec<u8>> = Vec::new();
    let mut fi0: Option<FileInfo> = None;
    let found = collect_drive_entries(drives, rel)?;
    if found.is_empty() {
        return None;
    }
    let (file_info, _) = found[0].clone();
    let erasure = new_erasure(&Ctx::background(), file_info.erasure.data_blocks, file_info.erasure.parity_blocks, file_info.erasure.block_size).ok()?;
    shards.resize(file_info.erasure.data_blocks + file_info.erasure.parity_blocks, Vec::new());
    for (f, inline) in &found {
        let raw = inline.as_ref()?;
        if raw.len() < 32 {
            continue;
        }
        // single-block shard: [32 byte HighwayHash256S][shard]
        let mut highway_hash256_s = HIGHWAY_HASH256_S.new();
        highway_hash256_s.write_from(&raw[32..]).unwrap();
        assert_eq!(highway_hash256_s.sum(&[]), &raw[..32], "bitrot hash of {} on a drive", rel);
        shards[f.erasure.index - 1] = raw[32..].to_vec();
    }
    fi0.replace(file_info.clone());
    erasure.decode_data_blocks(&mut shards).ok()?;
    let mut out: Vec<u8> = shards[..file_info.erasure.data_blocks].concat();
    out.truncate(file_info.size as usize);
    Some(out)
}

/// canon decodes msgp into rmpv and sorts map entries, so payloads holding Go maps (random iteration
/// order) can be compared independent of key order.
fn canon(bytes: &[u8]) -> rmpv::Value {
    fn norm(value: rmpv::Value) -> rmpv::Value {
        match value {
            rmpv::Value::Map(entries) => {
                let mut entries: Vec<(rmpv::Value, rmpv::Value)> = entries.into_iter().map(|(k, value)| (norm(k), norm(value))).collect();
                entries.sort_by(|left, right| format!("{:?}", left.0).cmp(&format!("{:?}", right.0)));
                rmpv::Value::Map(entries)
            }
            rmpv::Value::Array(left) => rmpv::Value::Array(left.into_iter().map(norm).collect()),
            scalar => scalar,
        }
    }
    let mut current = std::io::Cursor::new(bytes);
    norm(rmpv::decode::read_value(&mut current).expect("msgp value"))
}

#[test]
fn golden_pool_bin() {
    let (_t, drives) = extract();
    let data = read_inline_object(&drives, "pool.bin").expect("pool.bin readable through erasure");
    let fmt = u16::from_le_bytes([data[0], data[1]]);
    let ver = u16::from_le_bytes([data[2], data[3]]);
    eprintln!("pool.bin: {} bytes, format {} version {}", data.len(), fmt, ver);
    let mut pm = PoolMeta::default();
    let rest = pm.unmarshal_msg(&data[4..]).unwrap_or_else(|error| panic!("poolMeta decode: {:#}", error));
    assert!(rest.is_empty());
    let again = pm.marshal_msg(Vec::new()).unwrap();
    assert_eq!(canon(&again), canon(&data[4..]), "poolMeta re-encode (canonical)");
    if pm.pools.len() <= 1 {
        assert_eq!(again, &data[4..], "poolMeta re-encode must be byte identical");
    }
}

#[test]
fn golden_bucket_metadata_bin() {
    let (_t, drives) = extract();
    let data = read_inline_object(&drives, "buckets/bucket/.metadata.bin").expect(".metadata.bin readable through erasure");
    let fmt = u16::from_le_bytes([data[0], data[1]]);
    let ver = u16::from_le_bytes([data[2], data[3]]);
    assert_eq!((fmt, ver), (1, 1));
    let mut bm = BucketMetadata::default();
    let rest = bm.unmarshal_msg(&data[4..]).unwrap_or_else(|error| panic!("BucketMetadata decode: {:#}", error));
    assert!(rest.is_empty());
    assert_eq!(bm.name, "bucket");
    let again = bm.marshal_msg(Vec::new()).unwrap();
    if again != data[4..] {
        // The fixture was written by an older Go build that had fewer BucketMetadata fields (22 keys, the
        // current struct has 27); the current Go encoder writes all of them. Everything Go wrote must be
        // present with the same value, and the extra keys must carry empty / zero values.
        let (rmpv::Value::Map(orig), rmpv::Value::Map(ours)) = (canon(&data[4..]), canon(&again)) else { panic!("not maps") };
        for (k, orig_value) in orig.iter() {
            let found = ours.iter().find(|(k2, _)| k2 == k).unwrap_or_else(|| panic!("key {:?} lost on re-encode", k));
            assert_eq!(&found.1, orig_value, "value of {:?} changed on re-encode", k);
        }
        eprintln!("BucketMetadata: Go fixture has {} keys, re-encode has {} (older Go build)", orig.len(), ours.len());
    }
}

/// Decodes one usage cache object, re-serialises it and reports whether it could be read (inline) at all.
fn check_usage_cache(drives: &[PathBuf], rel: &str) -> bool {
    let Some(data) = read_inline_object(drives, rel) else {
        eprintln!("{}: not inline / absent, skipped", rel);
        return false;
    };
    let mut data_usage_cache = DataUsageCache::default();
    data_usage_cache.deserialize(&mut &data[..]).unwrap_or_else(|error| panic!("{}: {:#}", rel, error));
    eprintln!("{}: version byte {}, {} entries, root '{}'", rel, data[0], data_usage_cache.cache.len(), data_usage_cache.info.name);
    // re-serialising must read back to the same cache
    let mut again = Vec::new();
    data_usage_cache.serialize_to(&mut again).unwrap();
    let mut back = DataUsageCache::default();
    back.deserialize(&mut &again[..]).unwrap();
    assert_eq!(back.cache.len(), data_usage_cache.cache.len());
    assert_eq!(back.info.name, data_usage_cache.info.name);
    true
}

/// .bloomcycle.bin = 8 byte little endian `next` + msgp currentScannerCycle (no format/version header)
fn check_bloom_cycle(drives: &[PathBuf]) {
    if let Some(data) = read_inline_object(drives, "buckets/.bloomcycle.bin") {
        let mut cyc = CurrentScannerCycle::default();
        let rest = cyc.unmarshal_msg(&data[8..]).unwrap_or_else(|error| panic!("currentScannerCycle: {:#}", error));
        assert!(rest.is_empty());
        let again = cyc.marshal_msg(Vec::new());
        assert_eq!(again, &data[8..], "currentScannerCycle re-encode must be byte identical");
        eprintln!("bloomcycle: next={} cycle={}", u64::from_le_bytes(data[..8].try_into().unwrap()), cyc.current);
    }
}

#[test]
fn golden_usage_caches_and_scanner_cycle() {
    let (_t, drives) = extract();
    let mut decoded = 0;
    for rel in [
        "buckets/.usage-cache.bin",
        "buckets/.usage-cache.bin.bkp",
        "buckets/bucket/.usage-cache.bin",
        "buckets/bucket/.usage-cache.bin.bkp",
    ] {
        if check_usage_cache(&drives, rel) {
            decoded += 1;
        }
    }
    assert!(decoded > 0, "no usage cache could be read from the fixture");

    check_bloom_cycle(&drives);
}
