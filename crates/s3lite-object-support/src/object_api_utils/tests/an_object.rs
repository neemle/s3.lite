use s3lite_service_core::cmd::{
    AppState, SyncIoReader, check_object_name_for_length_and_slash, get_complete_multipart_md5,
    get_disk_infos, has_prefix, has_space_for, is_string_equal, is_valid_bucket_name,
    is_valid_bucket_or_sys_name, new_get_object_reader_from_reader, part_number_to_range_spec,
};
use std::sync::Arc;
use s3lite_types::cmd::{CompletePart, DiskInfo, ObjectInfo, ObjectNamePrefixAsSlash, ObjectNameTooLong, ObjectPartInfo};
use s3lite_ports::cmd::ObjectOptions;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use crate::{
    SyncGetObjectReader, check_roundtrip, compress_self_test, compression_index_encrypter,
    exclude_for_compression, get_hosts_slice, has_pattern, has_string_suffix_in_slice,
    is_compressible, new_s2_compress_reader, new_s2_compress_stream,
};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::reloc::api_errors::TamperError;
use s3lite_kernel::domain::kernel::pathjoin::{get_key_separator, paths_join_prefix};
use s3lite_types::domain::types::get_md5_hash;
use s3lite_kernel::domain::kernel::bucketname::{
    is_reserved_or_invalid_bucket, is_sys_meta_bucket, is_sys_reserved_bucket,
};
use s3lite_service_core::internal::config::{compress, dns};
use s3lite_crypto::internal::crypto;

pub(super) fn headers(pairs: &[(&str, &str)]) -> ::http::HeaderMap {
    let mut map = ::http::HeaderMap::new();
    for (name, value) in pairs {
        map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    map
}

pub(super) fn compression(enabled: bool, extensions: &[&str], mime_types: &[&str]) -> compress::Config {
    compress::Config {
        enabled,
        allow_encrypted: false,
        extensions: extensions.iter().map(ToString::to_string).collect(),
        mime_types: mime_types.iter().map(ToString::to_string).collect(),
    }
}

#[test]
fn the_key_separator_is_a_colon() {
    assert_eq!(get_key_separator(), ":");
}

#[test]
fn bucket_names_follow_the_dns_rules_and_may_not_look_like_an_ip_address() {
    for valid in ["abc", "my-bucket", "a.b.c", "1.2.3", "1.2.3.4.5", "a-1.b2", &"x".repeat(63)] {
        assert!(is_valid_bucket_name(valid), "{valid}");
    }
    let too_long = "x".repeat(64);
    for invalid in ["ab", "", &too_long, "-abc", "abc-", "a..b", ".abc", "abc.", "ABC", "a_b", "a{b", "a b", "192.168.1.1", "1.2.3.-4"] {
        assert!(!is_valid_bucket_name(invalid), "{invalid}");
    }
}

#[test]
fn the_meta_bucket_is_also_a_valid_name_where_system_names_are_allowed() {
    let sys = SysDirs::new(".s3lite.sys").unwrap();
    assert!(is_valid_bucket_or_sys_name(&sys, ".s3lite.sys"));
    assert!(is_valid_bucket_or_sys_name(&sys, "photos"));
    assert!(!is_valid_bucket_or_sys_name(&sys, ".other"));
    assert!(is_sys_meta_bucket(&sys, ".s3lite.sys"));
    assert!(!is_sys_meta_bucket(&sys, "photos"));
    assert!(is_sys_reserved_bucket(SYS_RESERVED_BUCKET));
    assert!(!is_sys_reserved_bucket("photos"));
}

#[test]
fn reserved_and_invalid_bucket_entries_are_ignored_by_the_listings() {
    let sys = SysDirs::new(".s3lite.sys").unwrap();
    assert!(is_reserved_or_invalid_bucket("", true, &sys));
    assert!(is_reserved_or_invalid_bucket(".s3lite.sys/", false, &sys));
    assert!(is_reserved_or_invalid_bucket(SYS_RESERVED_BUCKET, false, &sys));
    assert!(is_reserved_or_invalid_bucket("UPPER", true, &sys));
    assert!(!is_reserved_or_invalid_bucket("UPPER", false, &sys));
    assert!(!is_reserved_or_invalid_bucket("photos/", true, &sys));
    assert!(!is_reserved_or_invalid_bucket("photos", false, &sys));
}

#[test]
fn an_object_name_may_not_be_longer_than_1024_bytes_or_start_with_a_slash() {
    assert!(check_object_name_for_length_and_slash("b", &"a".repeat(1024)).is_ok());
    let too_long = check_object_name_for_length_and_slash("b", &"a".repeat(1025)).unwrap_err();
    assert!(s3lite_errkit::find::<_, ObjectNameTooLong>(&too_long).is_some());
    let slash = check_object_name_for_length_and_slash("b", "/a").unwrap_err();
    assert!(s3lite_errkit::find::<_, ObjectNamePrefixAsSlash>(&slash).is_some());
}

#[test]
fn string_helpers_join_and_compare() {
    assert_eq!(paths_join_prefix("root", &["a", "b/"]), vec!["root/a".to_string(), "root/b/".to_string()]);
    assert!(has_prefix("abc", "ab") && !has_prefix("abc", "bc"));
    assert!(is_string_equal("a", "a") && !is_string_equal("a", "b"));
}

#[test]
fn the_dns_records_of_a_federation_become_host_and_port_pairs() {
    let record = |host: &str, port: Option<u16>| dns::SrvRecord { host: host.to_string(), port: port.map(serde_json::Number::from), ..Default::default() };
    let hosts = get_hosts_slice(&[record("10.0.0.1", Some(9000)), record("example.com", None)]);
    assert_eq!(hosts, vec!["10.0.0.1:9000".to_string(), "example.com:".to_string()]);
}

fn part(number: i32, e_tag: &str) -> CompletePart {
    CompletePart { part_number: number, e_tag: e_tag.to_string(), ..Default::default() }
}

#[test]
fn the_multipart_etag_is_the_md5_of_the_part_md5s_and_the_part_count() {
    let first = "5d41402abc4b2a76b9719d911017c592";
    let second = "7d793037a0760186574b0282f2f435e7";
    let mut joined = hex::decode(first).unwrap();
    joined.extend(hex::decode(second).unwrap());
    let expected = format!("{}-2", get_md5_hash(&joined));
    assert_eq!(get_complete_multipart_md5(&[part(1, first), part(2, &format!("\"{second}\""))]), expected);
}

#[test]
fn a_part_etag_that_is_not_hex_enters_the_digest_as_its_text() {
    let expected = format!("{}-1", get_md5_hash(b"not-hex"));
    assert_eq!(get_complete_multipart_md5(&[part(1, "not-hex")]), expected);
}

#[test]
fn a_standard_extension_or_content_type_is_never_compressed() {
    let everything = compression(true, &[], &[]);
    assert!(!exclude_for_compression(&headers(&[]), "notes.txt", &everything));
    assert!(exclude_for_compression(&headers(&[]), "backup.ZIP", &everything));
    assert!(exclude_for_compression(&headers(&[("content-type", "video/mp4")]), "clip", &everything));
    assert!(!exclude_for_compression(&headers(&[("content-type", "text/plain")]), "clip", &everything));
    assert!(exclude_for_compression(&headers(&[]), "notes.txt", &compression(false, &[], &[])));
}

#[test]
fn compression_filters_include_by_extension_or_by_content_type() {
    let by_extension = compression(true, &[".log"], &[]);
    assert!(!exclude_for_compression(&headers(&[]), "server.LOG", &by_extension));
    assert!(exclude_for_compression(&headers(&[]), "server.txt", &by_extension));
    let by_type = compression(true, &[], &["text/*"]);
    assert!(!exclude_for_compression(&headers(&[("content-type", "text/csv")]), "data", &by_type));
    assert!(exclude_for_compression(&headers(&[("content-type", "image/svg")]), "data", &by_type));
    let both = compression(true, &[".log"], &["text/*"]);
    assert!(!exclude_for_compression(&headers(&[("content-type", "text/csv")]), "data.bin", &both));
}

#[test]
fn encrypted_writes_are_compressed_only_where_the_configuration_allows_it() {
    let sse_s3 = headers(&[("x-amz-server-side-encryption", "AES256")]);
    let sse_c = headers(&[("x-amz-server-side-encryption-customer-algorithm", "AES256")]);
    let mut allowed = compression(true, &[], &[]);
    assert!(exclude_for_compression(&sse_s3, "a.txt", &allowed));
    allowed.allow_encrypted = true;
    assert!(!exclude_for_compression(&sse_s3, "a.txt", &allowed));
    assert!(exclude_for_compression(&sse_c, "a.txt", &allowed), "SSE-C is never compressed");
}

#[test]
fn suffix_and_pattern_lists_match_without_regard_to_case() {
    assert!(has_string_suffix_in_slice("Photo.JPG", &[".png", ".jpg"]));
    assert!(!has_string_suffix_in_slice("Photo.gif", &[".png", ".jpg"]));
    assert!(has_string_suffix_in_slice("anything", &["*"]));
    assert!(has_pattern(&["video/*"], "video/mp4"));
    assert!(!has_pattern(&["video/*"], "text/plain"));
    assert!(!has_pattern::<&str>(&[], "text/plain"));
}

fn object_with_parts(sizes: &[(i64, i64)]) -> ObjectInfo {
    let parts = sizes.iter().enumerate().map(|(index, (size, actual))| ObjectPartInfo { number: index + 1, size: *size, actual_size: *actual, ..Default::default() }).collect();
    ObjectInfo { size: sizes.iter().map(|(size, _)| size).sum(), parts, ..Default::default() }
}

#[test]
fn a_part_number_selects_the_byte_range_of_that_part() {
    let info = object_with_parts(&[(10, 10), (20, 20), (5, 5)]);
    let range = |number| part_number_to_range_spec(&info, number).unwrap().map(|spec| (spec.start, spec.end));
    assert_eq!(range(1), Some((0, 9)));
    assert_eq!(range(2), Some((10, 29)));
    assert_eq!(range(3), Some((30, 34)));
    assert_eq!(part_number_to_range_spec(&ObjectInfo::default(), 1).unwrap().map(|spec| spec.start), None);
    let mut without_parts = object_with_parts(&[]);
    without_parts.size = 10;
    assert!(part_number_to_range_spec(&without_parts, 1).unwrap().is_none(), "no part is known of an object that has a size");
    assert_eq!(range(9), Some((30, 34)), "a part number past the last part reads the last one");
}

#[test]
fn the_parts_of_an_encrypted_object_are_measured_in_plaintext() {
    let mut info = object_with_parts(&[(1032, 0), (532, 0)]);
    info.user_defined.insert(crypto::META_MULTIPART.to_string(), String::new());
    let spec = part_number_to_range_spec(&info, 2).unwrap().unwrap();
    assert_eq!((spec.start, spec.end), (1000, 1499));
}

#[test]
fn an_encrypted_part_of_an_impossible_size_is_reported_as_tampered() {
    let mut info = object_with_parts(&[(10, 0)]);
    info.user_defined.insert(crypto::META_MULTIPART.to_string(), String::new());
    let error = part_number_to_range_spec(&info, 1).unwrap_err();
    assert!(s3lite_errkit::has(&error, &TamperError::ObjectTampered));
}

fn disk(total: u64, used: u64) -> DiskInfo {
    DiskInfo { total, used, free: total - used, free_inodes: 1_000_000, used_inodes: 10, ..Default::default() }
}

fn four(disk: &DiskInfo) -> Vec<Option<DiskInfo>> {
    vec![Some(disk.clone()); 4]
}

#[test]
fn an_object_fits_when_every_drive_has_room_and_the_fill_fraction_is_kept() {
    let state = AppState::new();
    assert!(has_space_for(state.host_ports(), &four(&disk(1000, 100)), 100).unwrap());
    assert!(!has_space_for(state.host_ports(), &four(&disk(1000, 100)), 4000).unwrap(), "more than the drives hold");
    assert!(!has_space_for(state.host_ports(), &four(&disk(1000, 995)), 1).unwrap(), "above the fill fraction after the write");
}

#[test]
fn an_object_of_unknown_size_is_assumed_to_be_large() {
    let state = AppState::new();
    assert!(!has_space_for(state.host_ports(), &four(&disk(1 << 20, 0)), -1).unwrap());
    assert!(has_space_for(state.host_ports(), &four(&disk(1 << 40, 0)), -1).unwrap());
}

#[test]
fn drives_whose_used_space_leaves_too_little_in_total_refuse_the_object() {
    let state = AppState::new();
    let mut crowded = disk(1 << 30, 0);
    crowded.used = (1 << 30) - 10;
    assert!(!has_space_for(state.host_ports(), &four(&crowded), 25).unwrap(), "each drive has room by its free bytes, the sum of the free space is short");
}

#[test]
fn drives_short_of_free_space_or_inodes_refuse_the_object() {
    let state = AppState::new();
    let mut tight = disk(1000, 0);
    tight.free = 10;
    let mixed = vec![Some(disk(1000, 0)), Some(disk(1000, 0)), Some(disk(1000, 0)), Some(tight)];
    assert!(!has_space_for(state.host_ports(), &mixed, 100).unwrap(), "one drive cannot take its share");
    let mut few_inodes = disk(1000, 0);
    few_inodes.free_inodes = 10;
    assert!(!has_space_for(state.host_ports(), &four(&few_inodes), 1).unwrap());
    state.cells.rt.is_erasure_sd.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(has_space_for(state.host_ports(), &four(&few_inodes), 1).unwrap(), "single-drive mode does not count inodes");
}

#[test]
fn without_a_majority_of_usable_drives_the_space_cannot_be_told() {
    let state = AppState::new();
    let mut failing = disk(1000, 0);
    failing.error = "i/o error".to_string();
    failing.total = 0;
    let mut empty = disk(1000, 0);
    empty.total = 0;
    let unusable = vec![None, Some(failing), Some(empty), Some(disk(1000, 0))];
    let error = has_space_for(state.host_ports(), &unusable, 1).unwrap_err();
    assert!(error.to_string().contains("need 3, found 1"), "{error}");
    assert!(has_space_for(state.host_ports(), &[], 1).is_err());
}

#[tokio::test]
async fn the_compression_self_test_passes_and_notices_a_mismatch() {
    compress_self_test().await.expect("the compressor round-trips");
    check_roundtrip(b"abc", b"abc").expect("equal");
    let error = check_roundtrip(b"abc", b"abd").unwrap_err();
    assert!(error.to_string().contains("roundtrip mismatch"), "{error}");
}

pub(super) fn cleanup_log(log: &Arc<parking_lot::Mutex<Vec<&'static str>>>, name: &'static str) -> Box<dyn FnOnce() + Send> {
    let log = log.clone();
    Box::new(move || log.lock().push(name))
}
