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

fn str_(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    if text.len() < 32 {
        out.push(0xa0 | text.len() as u8);
    } else {
        out.push(0xd9);
        out.push(text.len() as u8);
    }
    out.extend_from_slice(text.as_bytes());
    out
}

fn arr(n: usize) -> Vec<u8> {
    if n < 16 {
        vec![0x90 | n as u8]
    } else {
        let mut out = vec![0xdc];
        out.extend_from_slice(&(n as u16).to_be_bytes());
        out
    }
}

fn map(n: usize) -> Vec<u8> {
    assert!(n < 16);
    vec![0x80 | n as u8]
}

/// unsigned, smallest encoding (msgp AppendUint64)
fn msgp_uint(number: u64) -> Vec<u8> {
    match number {
        0..=127 => vec![number as u8],
        128..=255 => vec![0xcc, number as u8],
        256..=65535 => cat(&[&[0xcd], &(number as u16).to_be_bytes()]),
        65536..=0xffff_ffff => cat(&[&[0xce], &(number as u32).to_be_bytes()]),
        _ => cat(&[&[0xcf], &number.to_be_bytes()]),
    }
}

/// signed int64 that tinylib writes as int64 (values that do not fit 32 bits)
fn i64_(number: i64) -> Vec<u8> {
    assert!(number > i32::MAX as i64 || number < i32::MIN as i64);
    cat(&[&[0xd3], &number.to_be_bytes()])
}

fn bin(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() <= 255 {
        cat(&[&[0xc4, bytes.len() as u8], bytes])
    } else {
        cat(&[&[0xc5], &(bytes.len() as u16).to_be_bytes(), bytes])
    }
}

fn time_(secs: i64, ns: u32) -> Vec<u8> {
    cat(&[&[0xc7, 12, 5], &secs.to_be_bytes(), &ns.to_be_bytes()])
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.iter().flat_map(|part| part.iter().copied()).collect()
}

// ---- legacy usage caches ----

const NEW_LEN: usize = 11; // dataUsageBucketLen
const V1_LEN: usize = 7; // dataUsageBucketLenV1

fn hist(values: &[u64]) -> Vec<u8> {
    let mut test_arr = arr(values.len());
    for value in values {
        test_arr.extend(msgp_uint(*value));
    }
    test_arr
}

fn children(texts: &[&str]) -> Vec<u8> {
    let mut test_arr = arr(texts.len());
    for k in texts {
        test_arr.extend(str_(k));
    }
    test_arr
}

fn info() -> Vec<u8> {
    // dataUsageCacheInfo: Name, NextCycle (uint32), LastUpdate (time), SkipHealing
    cat(&[&map(4), &str_("Name"), &str_("/"), &str_("NextCycle"), &msgp_uint(7), &str_("LastUpdate"), &time_(1_700_000_000, 0), &str_("SkipHealing"), &[0xc3]])
}

fn zstd_file(ver: u8, msgp: &[u8]) -> Vec<u8> {
    let mut out = vec![ver];
    out.extend(zstd::stream::encode_all(msgp, 1).unwrap());
    out
}

fn nonzero_hist_new() -> Vec<u64> {
    let mut histogram = vec![0u64; NEW_LEN];
    histogram[0] = 4;
    histogram[5] = 2;
    histogram
}

/// cache with two entries: "/" (child "b") and "b" (leaf), entry bytes supplied by the closure
fn cache_bytes(entry_root: Vec<u8>, entry_leaf: Vec<u8>) -> Vec<u8> {
    cat(&[&map(2), &str_("Info"), &info(), &str_("Cache"), &map(2), &str_("/"), &entry_root, &str_("b"), &entry_leaf])
}

fn tuple_v2_v3(size: u64, objects: u64, kids: &[&str]) -> Vec<u8> {
    cat(&[&arr(4), &msgp_uint(size), &msgp_uint(objects), &hist(&nonzero_hist_new()), &children(kids)])
}

fn tuple_v4(size: u64, objects: u64, kids: &[&str]) -> Vec<u8> {
    cat(&[&arr(4), &children(kids), &msgp_uint(size), &msgp_uint(objects), &hist(&nonzero_hist_new())])
}

fn tuple_v5_v6(size: u64, objects: u64, versions: u64, kids: &[&str], compacted: bool) -> Vec<u8> {
    cat(&[&arr(6), &children(kids), &msgp_uint(size), &msgp_uint(objects), &msgp_uint(versions), &hist(&nonzero_hist_new()), &[if compacted { 0xc3 } else { 0xc2 }]])
}

fn load(file: &[u8]) -> DataUsageCache {
    let mut data_usage_cache = DataUsageCache::default();
    data_usage_cache.deserialize(&mut &file[..]).unwrap_or_else(|error| panic!("deserialize: {error:#}"));
    data_usage_cache
}

fn check_common(data_usage_cache: &DataUsageCache) {
    check_common_info(data_usage_cache);
    check_common_entries(data_usage_cache);
}

fn check_common_info(data_usage_cache: &DataUsageCache) {
    assert_eq!(data_usage_cache.info.name, "/");
    assert_eq!(data_usage_cache.info.next_cycle, 7);
    assert!(data_usage_cache.info.skip_healing);
    assert_eq!(data_usage_cache.info.last_update.timestamp(), 1_700_000_000);
}

fn check_common_entries(data_usage_cache: &DataUsageCache) {
    assert_eq!(data_usage_cache.cache.len(), 2);
    let root = &data_usage_cache.cache["/"];
    assert_eq!((root.size, root.objects), (1000, 30));
    assert!(root.children.contains("b") && root.children.len() == 1);
    assert_eq!(root.obj_sizes.0.to_vec(), nonzero_hist_new());
    let leaf = &data_usage_cache.cache["b"];
    assert_eq!((leaf.size, leaf.objects), (10, 3));
    assert!(leaf.children.is_empty());
}

#[test]
fn legacy_usage_cache_v2_v3_v4_migrate_with_computed_compaction() {
    let cases: Vec<(u8, fn(u64, u64, &[&str]) -> Vec<u8>)> = vec![(2, tuple_v2_v3), (3, tuple_v2_v3), (4, tuple_v4)];
    for (ver, mk) in cases {
        let file = zstd_file(ver, &cache_bytes(mk(1000, 30, &["b"]), mk(10, 3, &[])));
        let data_usage_cache = load(&file);
        check_common(&data_usage_cache);
        // Go: Compacted = len(Children) == 0 && key != Info.Name
        assert!(!data_usage_cache.cache["/"].compacted, "v{ver} root");
        assert!(data_usage_cache.cache["b"].compacted, "v{ver} leaf");
        // no versions in these formats
        assert_eq!(data_usage_cache.cache["/"].versions, 0);
    }
}

#[test]
fn legacy_usage_cache_v5_drops_versions_and_recomputes_compaction() {
    // V5 entries carry Versions and Compacted, the Go migration copies neither (it recomputes Compacted)
    let file = zstd_file(5, &cache_bytes(tuple_v5_v6(1000, 30, 99, &["b"], true), tuple_v5_v6(10, 3, 99, &[], false)));
    let data_usage_cache = load(&file);
    check_common(&data_usage_cache);
    assert!(!data_usage_cache.cache["/"].compacted);
    assert!(data_usage_cache.cache["b"].compacted);
    assert_eq!(data_usage_cache.cache["/"].versions, 0);
}

#[test]
fn legacy_usage_cache_v6_keeps_versions_and_compacted() {
    let file = zstd_file(6, &cache_bytes(tuple_v5_v6(1000, 30, 99, &["b"], true), tuple_v5_v6(10, 3, 5, &[], false)));
    let data_usage_cache = load(&file);
    check_common(&data_usage_cache);
    assert!(data_usage_cache.cache["/"].compacted);
    assert!(!data_usage_cache.cache["b"].compacted);
    assert_eq!((data_usage_cache.cache["/"].versions, data_usage_cache.cache["b"].versions), (99, 5));
}

struct V7Entry<'a> {
    size: u64,
    objects: u64,
    versions: u64,
    kids: &'a [&'a str],
    compacted: bool,
    szs: &'a [u64],
}

fn v7_entry(entry: &V7Entry<'_>) -> Vec<u8> {
    // msgp map, short keys: ch sz os vs dms szs vh c (ats is omitempty and nil)
    cat(&[
        &map(8),
        &str_("ch"), &children(entry.kids),
        &str_("sz"), &msgp_uint(entry.size),
        &str_("os"), &msgp_uint(entry.objects),
        &str_("vs"), &msgp_uint(entry.versions),
        &str_("dms"), &msgp_uint(1),
        &str_("szs"), &hist(entry.szs),
        &str_("vh"), &hist(&[1, 2, 3, 4, 5, 6, 7]),
        &str_("c"), &[if entry.compacted { 0xc3 } else { 0xc2 }],
    ])
}

#[test]
fn legacy_usage_cache_v7_merges_the_v1_histogram() {
    assert_eq!(V1_LEN, 7);
    let root_entry = V7Entry { size: 1000, objects: 30, versions: 31, kids: &["b"], compacted: false, szs: &[1, 2, 3, 4, 5, 6, 7] };
    let leaf_entry = V7Entry { size: 10, objects: 3, versions: 3, kids: &[], compacted: true, szs: &[0; V1_LEN] };
    let file = zstd_file(7, &cache_bytes(v7_entry(&root_entry), v7_entry(&leaf_entry)));
    let data_usage_cache = load(&file);
    assert_eq!(data_usage_cache.cache.len(), 2);
    let root = &data_usage_cache.cache["/"];
    assert_eq!((root.size, root.objects, root.versions), (1000, 30, 31));
    // Go mergeV1: the intervals common to both histograms are added; the V1 interval 1024B-1MB maps to the
    // new BETWEEN_1024B_AND_1_MB slot (index 5), the four sub-intervals of the new histogram stay empty
    assert_eq!(root.obj_sizes.0.to_vec(), vec![1, 0, 0, 0, 0, 2, 3, 4, 5, 6, 7]);
    assert!(data_usage_cache.cache["b"].compacted && !root.compacted);
}

#[test]
fn legacy_usage_cache_rejects_bad_input_without_panicking() {
    let good = zstd_file(2, &cache_bytes(tuple_v2_v3(1, 1, &["b"]), tuple_v2_v3(1, 1, &[])));
    // version 1 is deprecated, an unknown version is an error
    let mut data_usage_cache = DataUsageCache::default();
    assert!(data_usage_cache.deserialize(&mut &[1u8][..]).is_err());
    assert!(data_usage_cache.deserialize(&mut &[99u8, 1, 2, 3][..]).is_err());
    assert!(data_usage_cache.deserialize(&mut &[][..]).is_err());
    // wrong tuple size / wrong histogram length are msgp ArrayErrors
    let bad = zstd_file(2, &cache_bytes(cat(&[&arr(3), &msgp_uint(1), &msgp_uint(1), &children(&[])]), tuple_v2_v3(1, 1, &[])));
    assert!(DataUsageCache::default().deserialize(&mut &bad[..]).is_err());
    let bad_hist = zstd_file(2, &cache_bytes(cat(&[&arr(4), &msgp_uint(1), &msgp_uint(1), &hist(&[1, 2, 3]), &children(&[])]), tuple_v2_v3(1, 1, &[])));
    assert!(DataUsageCache::default().deserialize(&mut &bad_hist[..]).is_err());
    // every truncation of the good file, and every single byte flipped
    for cut in 0..good.len() {
        let _ = DataUsageCache::default().deserialize(&mut &good[..cut][..]);
    }
    for pos in 0..good.len() {
        let mut test_good = good.clone();
        test_good[pos] ^= 0xff;
        let _ = DataUsageCache::default().deserialize(&mut &test_good[..]);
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
    cat(&[&map(3), &str_("Type"), &msgp_uint(2), &str_("DelObj"), &dm_bytes(), &str_("v"), &msgp_uint(0)])
}

/// header format 3: array of 7 {VersionID bin16, ModTime int64, Signature bin4, Type, Flags, EcN, EcM}
fn header_v3(signal: [u8; 4]) -> Vec<u8> {
    cat(&[&arr(7), &bin(&VID), &i64_(MOD_NS), &bin(&signal), &msgp_uint(2), &msgp_uint(0), &msgp_uint(0), &msgp_uint(0)])
}

fn header_v2(signal: [u8; 4]) -> Vec<u8> {
    cat(&[&arr(5), &bin(&VID), &i64_(MOD_NS), &bin(&signal), &msgp_uint(2), &msgp_uint(0)])
}

fn header_v1() -> Vec<u8> {
    cat(&[&arr(4), &bin(&VID), &i64_(MOD_NS), &msgp_uint(2), &msgp_uint(0)])
}

/// container as AppendTo writes it: "XL2 " 1.3, bin32(meta), crc as uint32 (xxh64 low 32 bits), inline data
fn container(hdr_ver: u8, meta_ver: u8, header: &[u8], body: &[u8], minor: u8) -> Vec<u8> {
    let metadata = cat(&[&msgp_uint(hdr_ver as u64), &msgp_uint(meta_ver as u64), &msgp_uint(1), &bin(header), &bin(body)]);
    let crc = xxhash_rust::xxh64::xxh64(&metadata, 0) as u32;
    cat(&[b"XL2 ", &[1, 0, minor, 0], &[0xc6], &(metadata.len() as u32).to_be_bytes(), &metadata, &[0xce], &crc.to_be_bytes()])
}

#[test]
fn xl_meta_format_3_delete_marker_loads_and_reencodes_exactly() {
    let buffer = container(3, 3, &header_v3(dm_signature()), &version_body(), 3);
    let mut x = XlMetaV2::default();
    x.load(&buffer).unwrap_or_else(|error| panic!("Load: {error:#}"));
    assert_eq!(x.versions.len(), 1);
    assert_eq!(x.meta_v, 3);
    assert_decoded_delete_marker_header(&x.versions[0].header);

    assert_header_recomputed_from_version(&x);

    // byte exact container (bin32 meta header, uint32 CRC, no inline data)
    assert_eq!(x.append_to(Vec::new()).unwrap(), buffer);

    assert_delete_marker_file_info(&buffer);
}

fn assert_decoded_delete_marker_header(version: &XlMetaV2VersionHeader) {
    assert_eq!(version.version_id, VID);
    assert_eq!(version.mod_time, MOD_NS);
    assert_eq!(version.signature, dm_signature());
    assert!(version.type_ == DELETE_TYPE);
    assert_eq!((version.flags.0, version.ec_n, version.ec_m), (0, 0, 0));
}

fn assert_header_recomputed_from_version(x: &XlMetaV2) {
    // the header computed from the decoded version equals the stored one (signature = xxh64 of the msgp bytes)
    let mut xl_meta_v2_version = XlMetaV2Version::default();
    assert!(xl_meta_v2_version.unmarshal_msg(&x.versions[0].meta).unwrap().is_empty());
    assert_eq!(xl_meta_v2_version.header(), x.versions[0].header);
    assert_eq!(xl_meta_v2_version.marshal_msg(Vec::new()).unwrap(), version_body());
}

fn assert_delete_marker_file_info(buffer: &[u8]) {
    // and a FileInfo that says delete marker
    let file_info = get_file_info(buffer, "bucket", "obj", "", FileInfoOpts::default()).unwrap();
    assert!(file_info.deleted);
    assert_eq!(file_info.version_id, "11121314-1516-1718-191a-1b1c1d1e1f20");
    assert_eq!(file_info.mod_time.timestamp(), 1_700_000_000);
    assert_eq!(file_info.mod_time.timestamp_subsec_nanos(), 123_456_789);
    assert_eq!(file_info.num_versions, 1);
    let fivs = get_all_file_info_versions(buffer, "bucket", "obj", true).unwrap();
    assert_eq!(fivs.versions.len(), 1);
    assert!(fivs.versions[0].deleted && fivs.versions[0].is_latest);
}

#[test]
fn xl_meta_header_formats_1_2_3() {
    assert_header_format_3();
    assert_header_format_2();
    assert_header_format_1();
    assert_header_wrong_sizes_and_future_version();
}

fn assert_header_format_3() {
    // format 3: 7 fields
    let mut v2_version_header = XlMetaV2VersionHeader::default();
    assert!(v2_version_header.unmarshal_v(3, &header_v3([1, 2, 3, 4])).unwrap().is_empty());
    assert_eq!((v2_version_header.version_id, v2_version_header.mod_time, v2_version_header.signature), (VID, MOD_NS, [1, 2, 3, 4]));
    assert_eq!(v2_version_header.marshal_msg(Vec::new()).unwrap(), header_v3([1, 2, 3, 4]));
}

fn assert_header_format_2() {
    // format 2 (5 fields, before EcN/EcM): the two are reset to 0
    let mut h2 = XlMetaV2VersionHeader::default();
    h2.ec_n = 9;
    h2.ec_m = 8;
    assert!(h2.unmarshal_v(2, &header_v2([1, 2, 3, 4])).unwrap().is_empty());
    assert_eq!((h2.signature, h2.ec_n, h2.ec_m), ([1, 2, 3, 4], 0, 0));
}

fn assert_header_format_1() {
    // format 1 (4 fields, never released): no signature
    let mut h1 = XlMetaV2VersionHeader::default();
    h1.signature = [9; 4];
    assert!(h1.unmarshal_v(1, &header_v1()).unwrap().is_empty());
    assert_eq!((h1.signature, h1.ec_n, h1.ec_m, h1.mod_time), ([0; 4], 0, 0, MOD_NS));
}

fn assert_header_wrong_sizes_and_future_version() {
    // a header of the wrong size for its declared version is an ArrayError
    assert!(XlMetaV2VersionHeader::default().unmarshal_v(3, &header_v2([0; 4])).is_err());
    assert!(XlMetaV2VersionHeader::default().unmarshal_v(2, &header_v3([0; 4])).is_err());
    assert!(XlMetaV2VersionHeader::default().unmarshal_v(1, &header_v2([0; 4])).is_err());
    // a header version from the future is refused
    assert!(XlMetaV2VersionHeader::default().unmarshal_v(4, &header_v3([0; 4])).is_err());
}

#[test]
fn xl_meta_format_2_container_loads_and_is_upgraded_on_save() {
    let signal = dm_signature();
    let buffer = container(2, 2, &header_v2(signal), &version_body(), 3);
    let mut x = XlMetaV2::default();
    x.load(&buffer).unwrap();
    assert_eq!(x.versions[0].header.signature, signal);
    assert_eq!((x.versions[0].header.ec_n, x.versions[0].header.ec_m), (0, 0));
    assert_eq!(x.meta_v, 2);
    // saved as header 3 / meta 3 (what the current Go writer emits), same version
    let out = x.append_to(Vec::new()).unwrap();
    assert_eq!(out, container(3, 3, &header_v3(signal), &version_body(), 3));
}

#[test]
fn xl_meta_version_checks() {
    assert_decode_xl_headers_checks();
    assert_check_xl2_v1_checks();
}

fn assert_decode_xl_headers_checks() {
    // decodeXLHeaders: header version, meta version, count
    assert!(decode_xl_headers(&[3, 3, 0]).is_ok());
    assert!(decode_xl_headers(&[4, 3, 0]).is_err(), "header version 4 is unknown");
    assert!(decode_xl_headers(&[3, 4, 0]).is_err(), "meta version 4 is unknown");
    assert!(decode_xl_headers(&[3, 3, 0xff]).is_err(), "negative count");
    assert!(decode_xl_headers(&[3, 3]).is_err(), "no count");
    let (n, hv, mv, rest) = decode_xl_headers(&[2, 1, 1, 0xc4, 0x00, 0xc4, 0x00, 0, 0]).unwrap();
    assert_eq!((n, hv, mv, rest.len()), (1, 2, 1, 6));
    // a count that the remaining bytes cannot hold is a corrupt file (and must not allocate)
    let error = decode_xl_headers(&[3, 3, 0xce, 0xff, 0xff, 0xff, 0xff, 0, 0]).unwrap_err();
    assert_eq!(error.to_string(), "file is corrupted");
}

fn assert_check_xl2_v1_checks() {
    // container header: magic, major version
    assert!(check_xl2_v1(b"XL2 \x01\x00\x03\x00payload").is_ok());
    let (payload, major, minor) = check_xl2_v1(b"XL2 1   payload").unwrap();
    assert_eq!((major, minor, payload), (1, 0, &b"payload"[..]));
    assert!(check_xl2_v1(b"XL2 \x02\x00\x00\x00payload").is_err(), "major 2 is a breaking change");
    assert!(check_xl2_v1(b"XL3 \x01\x00\x03\x00payload").is_err());
    assert!(check_xl2_v1(b"XL2 \x01\x00\x03\x00").is_err(), "no payload");
    // minor versions newer than the writer knows are not rejected by the header check (informational)
    assert!(check_xl2_v1(b"XL2 \x01\x00\x09\x00payload").is_ok());
}

#[test]
fn xl_meta_huge_version_count_is_a_corrupt_file() {
    // a well formed container (valid CRC) whose count claims 4 billion versions
    let metadata = cat(&[&msgp_uint(3), &msgp_uint(3), &[0xce, 0xff, 0xff, 0xff, 0xff]]);
    let crc = xxhash_rust::xxh64::xxh64(&metadata, 0) as u32;
    let buffer = cat(&[b"XL2 ", &[1, 0, 3, 0], &[0xc6], &(metadata.len() as u32).to_be_bytes(), &metadata, &[0xce], &crc.to_be_bytes()]);
    let mut x = XlMetaV2::default();
    let error = x.load(&buffer).unwrap_err();
    assert_eq!(error.to_string(), "file is corrupted");
    let error = get_file_info(&buffer, "b", "o", "", FileInfoOpts::default()).unwrap_err();
    assert_eq!(error.to_string(), "file is corrupted");
}

#[test]
fn xl_meta_damage_never_panics() {
    let good = container(3, 3, &header_v3(dm_signature()), &version_body(), 3);
    for cut in 0..good.len() {
        let _ = XlMetaV2::default().load(&good[..cut]);
        let _ = get_file_info(&good[..cut], "b", "o", "", FileInfoOpts::default());
    }
    for pos in 0..good.len() {
        for marker_byte in [0x00u8, 0xff, 0xc0, 0xdd, 0xc6] {
            let mut test_good = good.clone();
            test_good[pos] = marker_byte;
            let _ = XlMetaV2::default().load(&test_good);
            let _ = get_file_info(&test_good, "b", "o", "", FileInfoOpts::default());
            let _ = get_all_file_info_versions(&test_good, "b", "o", true);
        }
    }
}

#[test]
fn legacy_xl_json_converts_to_a_legacy_version() {
    // the pre-xl.meta (xl.json, "format":"xl") object: JSON of xlMetaV1Object
    let json = br#"{"version":"1.0.1","format":"xl","stat":{"size":3,"modTime":"2020-05-01T10:00:00.5Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":10485760,"index":1,"distribution":[1,2,3,4],"checksum":[{"name":"part.1","algorithm":"highwayhash256S","hash":"00ff"}]},"minio":{"release":"DEVELOPMENT.GOGET"},"meta":{"etag":"abc","content-type":"text/plain"},"parts":[{"number":1,"name":"part.1","etag":"","size":3,"actualSize":3}]}"#;
    let mut x = XlMetaV2::default();
    x.load_or_convert(json).unwrap_or_else(|error| panic!("LoadOrConvert: {error:#}"));
    assert_eq!(x.versions.len(), 1);
    assert!(x.versions[0].header.type_ == LEGACY_TYPE);
    assert_legacy_file_info(json);
    assert_legacy_round_trip(&x);
    // the same object with every key Go writes (stat.name/dir/mode, parts[].modTime, no `meta`): older files lack
    // some keys, newer ones carry all of them, both load
    let json_full = br#"{"version":"1.0.1","format":"xl","stat":{"size":3,"modTime":"2020-05-01T10:00:00.5Z","name":"","dir":false,"mode":0},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":10485760,"index":1,"distribution":[1,2,3,4]},"minio":{"release":"DEVELOPMENT.GOGET"},"parts":[{"number":1,"size":3,"actualSize":3,"modTime":"0001-01-01T00:00:00Z"}]}"#;
    assert_full_key_json_loads(json_full);
    assert_garbage_json_is_corrupt();
}

fn assert_legacy_file_info(json: &[u8]) {
    let file_info = get_file_info(json, "bucket", "obj", "", FileInfoOpts::default()).unwrap();
    assert_eq!(file_info.size, 3);
    assert_eq!(file_info.name, "obj");
    assert!(!file_info.deleted);
    assert_eq!(file_info.erasure.data_blocks, 2);
    assert_eq!(file_info.erasure.parity_blocks, 2);
    assert_eq!(file_info.metadata.get("etag").map(std::string::String::as_str), Some("abc"));
}

fn assert_legacy_round_trip(x: &XlMetaV2) {
    // converted container survives a save/load round trip
    let out = x.append_to(Vec::new()).unwrap();
    let mut y = XlMetaV2::default();
    y.load(&out).unwrap();
    assert_eq!(y.versions.len(), 1);
    assert!(y.versions[0].header.type_ == LEGACY_TYPE);
    assert_eq!(y.versions[0].header, x.versions[0].header);
}

fn assert_full_key_json_loads(json_full: &[u8]) {
    let mut z = XlMetaV2::default();
    z.load_or_convert(json_full).unwrap_or_else(|error| panic!("LoadOrConvert (full keys): {error:#}"));
    assert_eq!(z.versions.len(), 1);
}

fn assert_garbage_json_is_corrupt() {
    // JSON that is not an xl.json is a corrupt file for the drive, not a panic
    let error = XlMetaV2::default().load_or_convert(b"{ not json").unwrap_err();
    assert_eq!(error.to_string(), "file is corrupted");
    let error = XlMetaV2::default().load_or_convert(b"").unwrap_err();
    let _ = error;
}
