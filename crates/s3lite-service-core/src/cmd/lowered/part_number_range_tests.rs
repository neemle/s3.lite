use super::*;
use s3lite_types::cmd::ObjectPartInfo;

#[test]
fn an_empty_or_single_part_put_has_no_multipart_part_ranges() {
    assert!(part_number_to_range_spec(&ObjectInfo::default(), 1).unwrap().is_none());
    let source = ObjectInfo { size: 1024, ..Default::default() };
    assert!(part_number_to_range_spec(&source, 1).unwrap().is_none());
}

#[test]
fn an_encrypted_object_uses_plaintext_part_offsets_even_when_legacy_metadata_records_ciphertext_sizes() {
    let first = sio::encrypted_size(5 << 20).unwrap() as i64;
    let second = sio::encrypted_size(4096).unwrap() as i64;
    let mut source = ObjectInfo {
        size: first + second,
        user_defined: [(crypto::META_SEALED_KEY_S3.into(), String::new())].into_iter().collect(),
        parts: vec![
            ObjectPartInfo { number: 1, size: first, actual_size: first, ..Default::default() },
            ObjectPartInfo { number: 2, size: second, actual_size: second, ..Default::default() },
        ],
        ..Default::default()
    };
    let first_part = part_number_to_range_spec(&source, 1).unwrap().unwrap();
    assert_eq!((first_part.start, first_part.end), (0, (5 << 20) - 1));
    let second_part = part_number_to_range_spec(&source, 2).unwrap().unwrap();
    assert_eq!((second_part.start, second_part.end), (5 << 20, (5 << 20) + 4095));

    source.parts[1].size = 1;
    let error = part_number_to_range_spec(&source, 2).unwrap_err();
    assert!(s3lite_errkit::has(&error, &TamperError::ObjectTampered));
}

#[test]
fn the_copy_path_comparison_honors_case_sensitive_object_keys() {
    assert!(is_string_equal("records/Year/January", "records/Year/January"));
    assert!(!is_string_equal("records/Year/January", "records/Year/january"));
}
