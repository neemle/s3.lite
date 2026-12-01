use super::Range;

#[test]
fn needs_explicit_first_and_last_bytes() {
    let range = Range::parse(Some("bytes=3-10"));
    assert!(range.failure.is_none() && range.spec.is_some());
    assert!(range.check(11).is_ok());
    assert!(range.check(10).is_err(), "last byte beyond the source object");
    assert!(Range::parse(Some("bytes=-5")).failure.is_some(), "suffix ranges are rejected");
    assert!(Range::parse(Some("bytes=3-")).failure.is_some(), "an omitted last byte is rejected");
    assert!(Range::parse(Some("")).failure.is_some(), "a present but empty header is invalid");
}

#[test]
fn a_non_byte_range_keeps_the_reason_the_range_cannot_be_parsed() {
    let failure = Range::parse(Some("items=1-3")).failure.unwrap();

    assert_eq!(failure.code, "InvalidArgument");
    assert!(failure.description.contains("does not start with 'bytes='"));
}

#[test]
fn no_range_copies_the_whole_source() {
    let range = Range::parse(None);
    assert!(range.spec.is_none() && range.failure.is_none());
    assert!(range.check(0).is_ok());
}

#[test]
fn malformed_open_and_out_of_source_ranges_keep_their_error_kind() {
    use s3lite_types::cmd::HTTPRangeSpec;

    let malformed = Range::parse(Some("items=0-2")).failure.unwrap();
    assert_eq!(malformed.description, "'items=0-2' does not start with 'bytes='");
    let open_end = Range::parse(Some("bytes=3-")).failure.unwrap();
    assert!(open_end.description.contains("bytes=first-last"));

    let parsed = Range::parse(Some("bytes=10-11")).spec.unwrap();
    let outside = Range { spec: Some(parsed), failure: None }.check(10).unwrap_err();
    assert_eq!(outside.description, "Range specified is not valid for source object");
    let suffix = Range {
        spec: Some(HTTPRangeSpec { is_suffix_length: true, start: -2, end: -1 }),
        failure: None,
    }
    .check(10)
    .unwrap_err();
    assert_eq!(suffix.description, outside.description);
}
