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
