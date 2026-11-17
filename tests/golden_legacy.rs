//! DOS-83 M2b: legacy data-usage caches V2..V7 and header/meta format 3 of xl.meta.
//!
//! No Go-written fixture of these exists in go-src (only data-usage-v9 and the format 1.2/2 xl.meta files), so
//! the byte vectors below are DERIVED, not Go-captured: they are built here with a minimal independent msgpack
//! writer from the msgp spec and the Go struct field order (`dataUsageEntryV2..V7`, `xlMetaV2VersionHeader`,
//! `xlMetaV2DeleteMarker`, `AppendTo` of xl-storage-format-v2.go), and the expected signatures come from the
//! xxh64 crate, not from the code under test.
use s3lite_api::cmd::*;
use s3lite_types::cmd::*;

// ---- a minimal msgpack writer (independent of s3.lite::vendor::msgp) ----

fn str_(v: &str) -> Vec<u8> {
    let mut o = Vec::new();
    if v.len() < 32 {
        o.push(0xa0 | v.len() as u8);
    } else {
        o.push(0xd9);
        o.push(v.len() as u8);
    }
    o.extend_from_slice(v.as_bytes());
    o
}

fn arr(n: usize) -> Vec<u8> {
    if n < 16 {
        vec![0x90 | n as u8]
    } else {
        let mut o = vec![0xdc];
        o.extend_from_slice(&(n as u16).to_be_bytes());
        o
    }
}

fn map(n: usize) -> Vec<u8> {
    assert!(n < 16);
    vec![0x80 | n as u8]
}

/// unsigned, smallest encoding (msgp AppendUint64)
fn u(v: u64) -> Vec<u8> {
    match v {
        0..=127 => vec![v as u8],
        128..=255 => vec![0xcc, v as u8],
        256..=65535 => cat(&[&[0xcd], &(v as u16).to_be_bytes()]),
        65536..=0xffff_ffff => cat(&[&[0xce], &(v as u32).to_be_bytes()]),
        _ => cat(&[&[0xcf], &v.to_be_bytes()]),
    }
}

/// signed int64 that tinylib writes as int64 (values that do not fit 32 bits)
fn i64_(v: i64) -> Vec<u8> {
    assert!(v > i32::MAX as i64 || v < i32::MIN as i64);
    cat(&[&[0xd3], &v.to_be_bytes()])
}

fn bin(b: &[u8]) -> Vec<u8> {
    if b.len() <= 255 {
        cat(&[&[0xc4, b.len() as u8], b])
    } else {
        cat(&[&[0xc5], &(b.len() as u16).to_be_bytes(), b])
    }
}

fn time_(secs: i64, ns: u32) -> Vec<u8> {
    cat(&[&[0xc7, 12, 5], &secs.to_be_bytes(), &ns.to_be_bytes()])
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

// ---- legacy usage caches ----

const NEW_LEN: usize = 11; // dataUsageBucketLen
const V1_LEN: usize = 7; // dataUsageBucketLenV1

fn hist(vals: &[u64]) -> Vec<u8> {
    let mut o = arr(vals.len());
    for v in vals {
        o.extend(u(*v));
    }
    o
}

fn children(c: &[&str]) -> Vec<u8> {
    let mut o = arr(c.len());
    for k in c {
        o.extend(str_(k));
    }
    o
}

fn info() -> Vec<u8> {
    // dataUsageCacheInfo: Name, NextCycle (uint32), LastUpdate (time), SkipHealing
    cat(&[&map(4), &str_("Name"), &str_("/"), &str_("NextCycle"), &u(7), &str_("LastUpdate"), &time_(1_700_000_000, 0), &str_("SkipHealing"), &[0xc3]])
}

fn zstd_file(ver: u8, msgp: &[u8]) -> Vec<u8> {
    let mut o = vec![ver];
    o.extend(zstd::stream::encode_all(msgp, 1).unwrap());
    o
}

fn nonzero_hist_new() -> Vec<u64> {
    let mut h = vec![0u64; NEW_LEN];
    h[0] = 4;
    h[5] = 2;
    h
}

/// cache with two entries: "/" (child "b") and "b" (leaf), entry bytes supplied by the closure
fn cache_bytes(entry_root: Vec<u8>, entry_leaf: Vec<u8>) -> Vec<u8> {
    cat(&[&map(2), &str_("Info"), &info(), &str_("Cache"), &map(2), &str_("/"), &entry_root, &str_("b"), &entry_leaf])
}

fn tuple_v2_v3(size: u64, objects: u64, kids: &[&str]) -> Vec<u8> {
    cat(&[&arr(4), &u(size), &u(objects), &hist(&nonzero_hist_new()), &children(kids)])
}

fn tuple_v4(size: u64, objects: u64, kids: &[&str]) -> Vec<u8> {
    cat(&[&arr(4), &children(kids), &u(size), &u(objects), &hist(&nonzero_hist_new())])
}

fn tuple_v5_v6(size: u64, objects: u64, versions: u64, kids: &[&str], compacted: bool) -> Vec<u8> {
    cat(&[&arr(6), &children(kids), &u(size), &u(objects), &u(versions), &hist(&nonzero_hist_new()), &[if compacted { 0xc3 } else { 0xc2 }]])
}

fn load(file: &[u8]) -> dataUsageCache {
    let mut c = dataUsageCache::default();
    c.deserialize(&mut &file[..]).unwrap_or_else(|e| panic!("deserialize: {:#}", e));
    c
}

fn check_common(c: &dataUsageCache) {
    assert_eq!(c.Info.Name, "/");
    assert_eq!(c.Info.NextCycle, 7);
    assert!(c.Info.SkipHealing);
    assert_eq!(c.Info.LastUpdate.timestamp(), 1_700_000_000);
    assert_eq!(c.Cache.len(), 2);
    let root = &c.Cache["/"];
    assert_eq!((root.Size, root.Objects), (1000, 30));
    assert!(root.Children.contains("b") && root.Children.len() == 1);
    assert_eq!(root.ObjSizes.0.to_vec(), nonzero_hist_new());
    let leaf = &c.Cache["b"];
    assert_eq!((leaf.Size, leaf.Objects), (10, 3));
    assert!(leaf.Children.is_empty());
}

#[test]
fn legacy_usage_cache_v2_v3_v4_migrate_with_computed_compaction() {
    let cases: Vec<(u8, fn(u64, u64, &[&str]) -> Vec<u8>)> = vec![(2, tuple_v2_v3), (3, tuple_v2_v3), (4, tuple_v4)];
    for (ver, mk) in cases {
        let file = zstd_file(ver, &cache_bytes(mk(1000, 30, &["b"]), mk(10, 3, &[])));
        let c = load(&file);
        check_common(&c);
        // Go: Compacted = len(Children) == 0 && key != Info.Name
        assert!(!c.Cache["/"].Compacted, "v{} root", ver);
        assert!(c.Cache["b"].Compacted, "v{} leaf", ver);
        // no versions in these formats
        assert_eq!(c.Cache["/"].Versions, 0);
    }
}

#[test]
fn legacy_usage_cache_v5_drops_versions_and_recomputes_compaction() {
    // V5 entries carry Versions and Compacted, the Go migration copies neither (it recomputes Compacted)
    let file = zstd_file(5, &cache_bytes(tuple_v5_v6(1000, 30, 99, &["b"], true), tuple_v5_v6(10, 3, 99, &[], false)));
    let c = load(&file);
    check_common(&c);
    assert!(!c.Cache["/"].Compacted);
    assert!(c.Cache["b"].Compacted);
    assert_eq!(c.Cache["/"].Versions, 0);
}

#[test]
fn legacy_usage_cache_v6_keeps_versions_and_compacted() {
    let file = zstd_file(6, &cache_bytes(tuple_v5_v6(1000, 30, 99, &["b"], true), tuple_v5_v6(10, 3, 5, &[], false)));
    let c = load(&file);
    check_common(&c);
    assert!(c.Cache["/"].Compacted);
    assert!(!c.Cache["b"].Compacted);
    assert_eq!((c.Cache["/"].Versions, c.Cache["b"].Versions), (99, 5));
}

fn v7_entry(size: u64, objects: u64, versions: u64, kids: &[&str], compacted: bool, szs: &[u64]) -> Vec<u8> {
    // msgp map, short keys: ch sz os vs dms szs vh c (ats is omitempty and nil)
    cat(&[
        &map(8),
        &str_("ch"), &children(kids),
        &str_("sz"), &u(size),
        &str_("os"), &u(objects),
        &str_("vs"), &u(versions),
        &str_("dms"), &u(1),
        &str_("szs"), &hist(szs),
        &str_("vh"), &hist(&[1, 2, 3, 4, 5, 6, 7]),
        &str_("c"), &[if compacted { 0xc3 } else { 0xc2 }],
    ])
}

#[test]
fn legacy_usage_cache_v7_merges_the_v1_histogram() {
    assert_eq!(V1_LEN, 7);
    let file = zstd_file(7, &cache_bytes(v7_entry(1000, 30, 31, &["b"], false, &[1, 2, 3, 4, 5, 6, 7]), v7_entry(10, 3, 3, &[], true, &[0; V1_LEN])));
    let c = load(&file);
    assert_eq!(c.Cache.len(), 2);
    let root = &c.Cache["/"];
    assert_eq!((root.Size, root.Objects, root.Versions), (1000, 30, 31));
    // Go mergeV1: the intervals common to both histograms are added; the V1 interval 1024B-1MB maps to the
    // new BETWEEN_1024B_AND_1_MB slot (index 5), the four sub-intervals of the new histogram stay empty
    assert_eq!(root.ObjSizes.0.to_vec(), vec![1, 0, 0, 0, 0, 2, 3, 4, 5, 6, 7]);
    assert!(c.Cache["b"].Compacted && !root.Compacted);
}

#[test]
fn legacy_usage_cache_rejects_bad_input_without_panicking() {
    let good = zstd_file(2, &cache_bytes(tuple_v2_v3(1, 1, &["b"]), tuple_v2_v3(1, 1, &[])));
    // version 1 is deprecated, an unknown version is an error
    let mut c = dataUsageCache::default();
    assert!(c.deserialize(&mut &[1u8][..]).is_err());
    assert!(c.deserialize(&mut &[99u8, 1, 2, 3][..]).is_err());
    assert!(c.deserialize(&mut &[][..]).is_err());
    // wrong tuple size / wrong histogram length are msgp ArrayErrors
    let bad = zstd_file(2, &cache_bytes(cat(&[&arr(3), &u(1), &u(1), &children(&[])]), tuple_v2_v3(1, 1, &[])));
    assert!(dataUsageCache::default().deserialize(&mut &bad[..]).is_err());
    let bad_hist = zstd_file(2, &cache_bytes(cat(&[&arr(4), &u(1), &u(1), &hist(&[1, 2, 3]), &children(&[])]), tuple_v2_v3(1, 1, &[])));
    assert!(dataUsageCache::default().deserialize(&mut &bad_hist[..]).is_err());
    // every truncation of the good file, and every single byte flipped
    for cut in 0..good.len() {
        let _ = dataUsageCache::default().deserialize(&mut &good[..cut][..]);
    }
    for pos in 0..good.len() {
        let mut m = good.clone();
        m[pos] ^= 0xff;
        let _ = dataUsageCache::default().deserialize(&mut &m[..]);
    }
}

// ---- xl.meta header format 3, meta format 3 ----

const VID: [u8; 16] = [0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x20];
const MOD_NS: i64 = 1_700_000_000_123_456_789;

/// the delete marker as Go marshals it with a nil MetaSys: map of 2 {ID bin16, MTime int64}
fn dm_bytes() -> Vec<u8> {
    cat(&[&map(2), &str_("ID"), &bin(&VID), &str_("MTime"), &i64_(MOD_NS)])
}

/// xlMetaV2DeleteMarker.Signature with an empty MetaSys: hashDeterministicBytes(empty) = 0x1bbc7e1dde654743,
/// xor xxh64(marshal without MetaSys), folded to 32 bits little endian
fn dm_signature() -> [u8; 4] {
    let crc = 0x1bbc7e1dde654743u64 ^ xxhash_rust::xxh64::xxh64(&dm_bytes(), 0);
    ((crc ^ (crc >> 32)) as u32).to_le_bytes()
}

/// xlMetaV2Version of a delete marker: {Type: 2, DelObj, v: 0} (V1Obj and V2Obj omitted -> map of 3)
fn version_body() -> Vec<u8> {
    cat(&[&map(3), &str_("Type"), &u(2), &str_("DelObj"), &dm_bytes(), &str_("v"), &u(0)])
}

/// header format 3: array of 7 {VersionID bin16, ModTime int64, Signature bin4, Type, Flags, EcN, EcM}
fn header_v3(sig: [u8; 4]) -> Vec<u8> {
    cat(&[&arr(7), &bin(&VID), &i64_(MOD_NS), &bin(&sig), &u(2), &u(0), &u(0), &u(0)])
}

fn header_v2(sig: [u8; 4]) -> Vec<u8> {
    cat(&[&arr(5), &bin(&VID), &i64_(MOD_NS), &bin(&sig), &u(2), &u(0)])
}

fn header_v1() -> Vec<u8> {
    cat(&[&arr(4), &bin(&VID), &i64_(MOD_NS), &u(2), &u(0)])
}

/// container as AppendTo writes it: "XL2 " 1.3, bin32(meta), crc as uint32 (xxh64 low 32 bits), inline data
fn container(hdr_ver: u8, meta_ver: u8, header: &[u8], body: &[u8], minor: u8) -> Vec<u8> {
    let meta = cat(&[&u(hdr_ver as u64), &u(meta_ver as u64), &u(1), &bin(header), &bin(body)]);
    let crc = xxhash_rust::xxh64::xxh64(&meta, 0) as u32;
    cat(&[b"XL2 ", &[1, 0, minor, 0], &[0xc6], &(meta.len() as u32).to_be_bytes(), &meta, &[0xce], &crc.to_be_bytes()])
}

#[test]
fn xl_meta_format_3_delete_marker_loads_and_reencodes_exactly() {
    let buf = container(3, 3, &header_v3(dm_signature()), &version_body(), 3);
    let mut x = xlMetaV2::default();
    x.Load(&buf).unwrap_or_else(|e| panic!("Load: {:#}", e));
    assert_eq!(x.versions.len(), 1);
    assert_eq!(x.metaV, 3);
    let h = &x.versions[0].header;
    assert_eq!(h.VersionID, VID);
    assert_eq!(h.ModTime, MOD_NS);
    assert_eq!(h.Signature, dm_signature());
    assert!(h.Type == DeleteType);
    assert_eq!((h.Flags.0, h.EcN, h.EcM), (0, 0, 0));

    // the header computed from the decoded version equals the stored one (signature = xxh64 of the msgp bytes)
    let mut v = xlMetaV2Version::default();
    assert!(v.UnmarshalMsg(&x.versions[0].meta).unwrap().is_empty());
    assert_eq!(v.header(), *h);
    assert_eq!(v.MarshalMsg(Vec::new()).unwrap(), version_body());

    // byte exact container (bin32 meta header, uint32 CRC, no inline data)
    assert_eq!(x.AppendTo(Vec::new()).unwrap(), buf);

    // and a FileInfo that says delete marker
    let fi = getFileInfo(&buf, "bucket", "obj", "", fileInfoOpts::default()).unwrap();
    assert!(fi.Deleted);
    assert_eq!(fi.VersionID, "11121314-1516-1718-191a-1b1c1d1e1f20");
    assert_eq!(fi.ModTime.timestamp(), 1_700_000_000);
    assert_eq!(fi.ModTime.timestamp_subsec_nanos(), 123_456_789);
    assert_eq!(fi.NumVersions, 1);
    let fivs = getAllFileInfoVersions(&buf, "bucket", "obj", true).unwrap();
    assert_eq!(fivs.Versions.len(), 1);
    assert!(fivs.Versions[0].Deleted && fivs.Versions[0].IsLatest);
}

#[test]
fn xl_meta_header_formats_1_2_3() {
    // format 3: 7 fields
    let mut h = xlMetaV2VersionHeader::default();
    assert!(h.unmarshalV(3, &header_v3([1, 2, 3, 4])).unwrap().is_empty());
    assert_eq!((h.VersionID, h.ModTime, h.Signature), (VID, MOD_NS, [1, 2, 3, 4]));
    assert_eq!(h.MarshalMsg(Vec::new()).unwrap(), header_v3([1, 2, 3, 4]));
    // format 2 (5 fields, before EcN/EcM): the two are reset to 0
    let mut h2 = xlMetaV2VersionHeader::default();
    h2.EcN = 9;
    h2.EcM = 8;
    assert!(h2.unmarshalV(2, &header_v2([1, 2, 3, 4])).unwrap().is_empty());
    assert_eq!((h2.Signature, h2.EcN, h2.EcM), ([1, 2, 3, 4], 0, 0));
    // format 1 (4 fields, never released): no signature
    let mut h1 = xlMetaV2VersionHeader::default();
    h1.Signature = [9; 4];
    assert!(h1.unmarshalV(1, &header_v1()).unwrap().is_empty());
    assert_eq!((h1.Signature, h1.EcN, h1.EcM, h1.ModTime), ([0; 4], 0, 0, MOD_NS));
    // a header of the wrong size for its declared version is an ArrayError
    assert!(xlMetaV2VersionHeader::default().unmarshalV(3, &header_v2([0; 4])).is_err());
    assert!(xlMetaV2VersionHeader::default().unmarshalV(2, &header_v3([0; 4])).is_err());
    assert!(xlMetaV2VersionHeader::default().unmarshalV(1, &header_v2([0; 4])).is_err());
    // a header version from the future is refused
    assert!(xlMetaV2VersionHeader::default().unmarshalV(4, &header_v3([0; 4])).is_err());
}

#[test]
fn xl_meta_format_2_container_loads_and_is_upgraded_on_save() {
    let sig = dm_signature();
    let buf = container(2, 2, &header_v2(sig), &version_body(), 3);
    let mut x = xlMetaV2::default();
    x.Load(&buf).unwrap();
    assert_eq!(x.versions[0].header.Signature, sig);
    assert_eq!((x.versions[0].header.EcN, x.versions[0].header.EcM), (0, 0));
    assert_eq!(x.metaV, 2);
    // saved as header 3 / meta 3 (what the current Go writer emits), same version
    let out = x.AppendTo(Vec::new()).unwrap();
    assert_eq!(out, container(3, 3, &header_v3(sig), &version_body(), 3));
}

#[test]
fn xl_meta_version_checks() {
    // decodeXLHeaders: header version, meta version, count
    assert!(decodeXLHeaders(&[3, 3, 0]).is_ok());
    assert!(decodeXLHeaders(&[4, 3, 0]).is_err(), "header version 4 is unknown");
    assert!(decodeXLHeaders(&[3, 4, 0]).is_err(), "meta version 4 is unknown");
    assert!(decodeXLHeaders(&[3, 3, 0xff]).is_err(), "negative count");
    assert!(decodeXLHeaders(&[3, 3]).is_err(), "no count");
    let (n, hv, mv, rest) = decodeXLHeaders(&[2, 1, 1, 0xc4, 0x00, 0xc4, 0x00, 0, 0]).unwrap();
    assert_eq!((n, hv, mv, rest.len()), (1, 2, 1, 6));
    // a count that the remaining bytes cannot hold is a corrupt file (and must not allocate)
    let e = decodeXLHeaders(&[3, 3, 0xce, 0xff, 0xff, 0xff, 0xff, 0, 0]).unwrap_err();
    assert_eq!(e.to_string(), "file is corrupted");

    // container header: magic, major version
    assert!(checkXL2V1(b"XL2 \x01\x00\x03\x00payload").is_ok());
    let (payload, major, minor) = checkXL2V1(b"XL2 1   payload").unwrap();
    assert_eq!((major, minor, payload), (1, 0, &b"payload"[..]));
    assert!(checkXL2V1(b"XL2 \x02\x00\x00\x00payload").is_err(), "major 2 is a breaking change");
    assert!(checkXL2V1(b"XL3 \x01\x00\x03\x00payload").is_err());
    assert!(checkXL2V1(b"XL2 \x01\x00\x03\x00").is_err(), "no payload");
    // minor versions newer than the writer knows are not rejected by the header check (informational)
    assert!(checkXL2V1(b"XL2 \x01\x00\x09\x00payload").is_ok());
}

#[test]
fn xl_meta_huge_version_count_is_a_corrupt_file() {
    // a well formed container (valid CRC) whose count claims 4 billion versions
    let meta = cat(&[&u(3), &u(3), &[0xce, 0xff, 0xff, 0xff, 0xff]]);
    let crc = xxhash_rust::xxh64::xxh64(&meta, 0) as u32;
    let buf = cat(&[b"XL2 ", &[1, 0, 3, 0], &[0xc6], &(meta.len() as u32).to_be_bytes(), &meta, &[0xce], &crc.to_be_bytes()]);
    let mut x = xlMetaV2::default();
    let e = x.Load(&buf).unwrap_err();
    assert_eq!(e.to_string(), "file is corrupted");
    let e = getFileInfo(&buf, "b", "o", "", fileInfoOpts::default()).unwrap_err();
    assert_eq!(e.to_string(), "file is corrupted");
}

#[test]
fn xl_meta_damage_never_panics() {
    let good = container(3, 3, &header_v3(dm_signature()), &version_body(), 3);
    for cut in 0..good.len() {
        let _ = xlMetaV2::default().Load(&good[..cut]);
        let _ = getFileInfo(&good[..cut], "b", "o", "", fileInfoOpts::default());
    }
    for pos in 0..good.len() {
        for v in [0x00u8, 0xff, 0xc0, 0xdd, 0xc6] {
            let mut m = good.clone();
            m[pos] = v;
            let _ = xlMetaV2::default().Load(&m);
            let _ = getFileInfo(&m, "b", "o", "", fileInfoOpts::default());
            let _ = getAllFileInfoVersions(&m, "b", "o", true);
        }
    }
}

#[test]
fn legacy_xl_json_converts_to_a_legacy_version() {
    // the pre-xl.meta (xl.json, "format":"xl") object: JSON of xlMetaV1Object
    let json = br#"{"version":"1.0.1","format":"xl","stat":{"size":3,"modTime":"2020-05-01T10:00:00.5Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":10485760,"index":1,"distribution":[1,2,3,4],"checksum":[{"name":"part.1","algorithm":"highwayhash256S","hash":"00ff"}]},"minio":{"release":"DEVELOPMENT.GOGET"},"meta":{"etag":"abc","content-type":"text/plain"},"parts":[{"number":1,"name":"part.1","etag":"","size":3,"actualSize":3}]}"#;
    let mut x = xlMetaV2::default();
    x.LoadOrConvert(json).unwrap_or_else(|e| panic!("LoadOrConvert: {:#}", e));
    assert_eq!(x.versions.len(), 1);
    assert!(x.versions[0].header.Type == LegacyType);
    let fi = getFileInfo(json, "bucket", "obj", "", fileInfoOpts::default()).unwrap();
    assert_eq!(fi.Size, 3);
    assert_eq!(fi.Name, "obj");
    assert!(!fi.Deleted);
    assert_eq!(fi.Erasure.DataBlocks, 2);
    assert_eq!(fi.Erasure.ParityBlocks, 2);
    assert_eq!(fi.Metadata.get("etag").map(std::string::String::as_str), Some("abc"));
    // converted container survives a save/load round trip
    let out = x.AppendTo(Vec::new()).unwrap();
    let mut y = xlMetaV2::default();
    y.Load(&out).unwrap();
    assert_eq!(y.versions.len(), 1);
    assert!(y.versions[0].header.Type == LegacyType);
    assert_eq!(y.versions[0].header, x.versions[0].header);
    // the same object with every key Go writes (stat.name/dir/mode, parts[].modTime, no `meta`): older files lack
    // some keys, newer ones carry all of them, both load
    let json_full = br#"{"version":"1.0.1","format":"xl","stat":{"size":3,"modTime":"2020-05-01T10:00:00.5Z","name":"","dir":false,"mode":0},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":10485760,"index":1,"distribution":[1,2,3,4]},"minio":{"release":"DEVELOPMENT.GOGET"},"parts":[{"number":1,"size":3,"actualSize":3,"modTime":"0001-01-01T00:00:00Z"}]}"#;
    let mut z = xlMetaV2::default();
    z.LoadOrConvert(json_full).unwrap_or_else(|e| panic!("LoadOrConvert (full keys): {:#}", e));
    assert_eq!(z.versions.len(), 1);
    // JSON that is not an xl.json is a corrupt file for the drive, not a panic
    let e = xlMetaV2::default().LoadOrConvert(b"{ not json").unwrap_err();
    assert_eq!(e.to_string(), "file is corrupted");
    let e = xlMetaV2::default().LoadOrConvert(b"").unwrap_err();
    let _ = e;
}
