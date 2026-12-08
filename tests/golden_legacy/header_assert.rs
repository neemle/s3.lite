use s3lite_types::cmd::*;
use crate::cache_legacy::{arr, bin, cat, dm_bytes, dm_signature, i64_, map, msgp_uint, str_};
use crate::constants::{MOD_NS, VID};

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
    // saved as header 3 / meta 3 (what the current the reference writer emits), same version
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
    let json = &String::from(r#"{"version":"1.0.1","format":"xl","stat":{"size":3,"modTime":"2020-05-01T10:00:00.5Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":10485760,"index":1,"distribution":[1,2,3,4],"checksum":[{"name":"part.1","algorithm":"highwayhash256S","hash":"00ff"}]},"@vendor":{"release":"DEVELOPMENT.GOGET"},"meta":{"etag":"abc","content-type":"text/plain"},"parts":[{"number":1,"name":"part.1","etag":"","size":3,"actualSize":3}]}"#).replace("@vendor", &crate::vendor_fixture::compat_vendor_name()).into_bytes();
    let mut x = XlMetaV2::default();
    x.load_or_convert(json).unwrap_or_else(|error| panic!("LoadOrConvert: {error:#}"));
    assert_eq!(x.versions.len(), 1);
    assert!(x.versions[0].header.type_ == LEGACY_TYPE);
    assert_legacy_file_info(json);
    assert_legacy_round_trip(&x);
    // the same object with every key the reference writes (stat.name/dir/mode, parts[].modTime, no `meta`): older
    // files lack some keys, newer ones carry all of them, both load
    let json_full = &String::from(r#"{"version":"1.0.1","format":"xl","stat":{"size":3,"modTime":"2020-05-01T10:00:00.5Z","name":"","dir":false,"mode":0},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":10485760,"index":1,"distribution":[1,2,3,4]},"@vendor":{"release":"DEVELOPMENT.GOGET"},"parts":[{"number":1,"size":3,"actualSize":3,"modTime":"0001-01-01T00:00:00Z"}]}"#).replace("@vendor", &crate::vendor_fixture::compat_vendor_name()).into_bytes();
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
