use super::full_record;
use crate::{BucketRecord, CorsKeys, RecordError, decode, decode_onto, encode};
use s3lite_msgp as msgp;

#[test]
fn a_file_of_the_header_alone_or_less_holds_no_data() {
    for file in [&[][..], &[1], &[1, 0, 1, 0]] {
        let error = decode(file).unwrap_err();
        assert!(matches!(error, RecordError::NoData));
        assert_eq!(error.to_string(), "loadBucketMetadata: no data");
    }
}

#[test]
fn an_unknown_format_or_version_is_refused_by_its_number() {
    let error = decode(&[2, 0, 1, 0, 0x80]).unwrap_err();
    assert!(matches!(error, RecordError::UnknownFormat(2)));
    assert_eq!(error.to_string(), "loadBucketMetadata: unknown format: 2");
    let error = decode(&[1, 0, 3, 1, 0x80]).unwrap_err();
    assert!(matches!(error, RecordError::UnknownVersion(259)));
    assert_eq!(error.to_string(), "loadBucketMetadata: unknown version: 259");
}

#[test]
fn a_file_cut_short_at_any_place_is_refused() {
    let file = encode(&full_record(), CorsKeys::Written);
    for length in 5..file.len() {
        assert!(matches!(decode(&file[..length]), Err(RecordError::Malformed(_))), "cut at {length}");
    }
}

#[test]
fn a_value_of_the_wrong_type_names_its_key_and_gives_nothing_back() {
    for (key, value) in [("Name", 0xc3), ("Created", 0xc3), ("LockEnabled", 0xc0), ("PolicyConfigJSON", 0xc3), ("CorsConfigUpdatedAt", 0xc3)] {
        let mut body = msgp::append_map_header(Vec::new(), 1);
        body = msgp::append_string(body, key);
        body.push(value);
        let mut base = BucketRecord::empty();
        base.name = "kept".to_owned();
        let error = decode_onto(base, &[&[1, 0, 1, 0][..], &body].concat()).unwrap_err();
        assert!(error.to_string().contains(key), "{error}");
    }
}

#[test]
fn a_document_that_is_not_a_map_is_refused() {
    assert!(matches!(decode(&[1, 0, 1, 0, 0xc3]), Err(RecordError::Malformed(_))));
}
