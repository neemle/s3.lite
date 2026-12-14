//! Edge values of the bucket rules: expiry days before the modification time, a truncated legal hold and event names
//! outside the single types.
use crate::common::at;
use s3lite_bucket_rules::internal::bucket::lifecycle::expected_expiry_time;
use s3lite_bucket_rules::internal::bucket::object::lock::{LEGAL_HOLD_ON, parse_object_legal_hold};
use s3lite_bucket_rules::internal::event::Name;

#[test]
fn a_negative_number_of_days_expires_before_the_modification_day() {
    assert_eq!(expected_expiry_time(at(2020, 5, 21, 13, 42), -3), at(2020, 5, 19, 0, 0));
}

#[test]
fn a_legal_hold_that_ends_before_its_root_element_closes_is_refused() {
    let mut document = "<LegalHold><Status>ON</Status>".as_bytes();
    let error = parse_object_legal_hold(&mut document).expect_err("truncated");
    assert!(error.to_string().contains("unexpected EOF"), "{error}");
}

#[test]
fn a_comment_inside_a_legal_hold_is_skipped() {
    let mut document = "<LegalHold><!-- kept --><Status>ON</Status></LegalHold>".as_bytes();
    let hold = parse_object_legal_hold(&mut document).expect("a comment is no element");
    assert_eq!(hold.status, *LEGAL_HOLD_ON);
}

#[test]
fn an_event_name_outside_the_single_types_has_an_empty_mask() {
    for name in [Name(0), Name(1000), Name(-1)] {
        assert_eq!(name.mask(), 0, "{name:?}");
    }
}
