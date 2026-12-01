//! The msgpack record of a key rotation job: the encryption it writes with, the flags that decide which versions it
//! takes, and the endpoint each attempt reports to.
#![warn(unused_must_use)]

use super::*;
use crate::{BatchJobKV, BatchKeyRotateFilter, BatchKeyRotateNotification, SSEKMS};
use s3lite_time::Timestamp;

/// A filter with every rule of a rotation set.
fn filter() -> BatchKeyRotateFilter {
    BatchKeyRotateFilter {
        newer_than: 3_600_000_000_000,
        older_than: 86_400_000_000_000,
        created_after: Timestamp::from_secs_nanos(1_600_000_000, 0),
        created_before: Timestamp::from_secs_nanos(1_700_000_000, 250),
        tags: vec![BatchJobKV { key: "class".to_string(), value: "secret".to_string(), ..Default::default() }],
        metadata: vec![BatchJobKV { key: "content-type".to_string(), value: "image/*".to_string(), ..Default::default() }],
        kms_key_id: "key-of-the-rotation".to_string(),
    }
}

#[test]
fn the_encryption_a_key_rotation_writes_with_is_marshaled_and_read_back() {
    let encryption = BatchJobKeyRotateEncryption { type_: SSEKMS.clone(), key: "new-key".to_string(), context: "tenant=acme".to_string() };

    let bytes = encryption.marshal_msg(Vec::new()).expect("the encoding of an encryption cannot fail");
    assert_eq!(bytes, encryption.encode_msg(Vec::new()), "marshaling is the encoding of the same record");

    let mut read = BatchJobKeyRotateEncryption::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty(), "the whole record must be consumed");
    assert_eq!(read.type_, SSEKMS, "the type of the rotation is read back as it was written");
    assert_eq!(read.key, "new-key");
    assert_eq!(read.context, "tenant=acme");
}

#[test]
fn the_flags_of_a_key_rotation_are_marshaled_and_read_back_with_their_filter() {
    let flags = BatchJobKeyRotateFlags { filter: filter(), ..Default::default() };

    let bytes = flags.marshal_msg(Vec::new()).expect("the encoding of the flags cannot fail");
    assert_eq!(bytes, flags.encode_msg(Vec::new()));

    let mut read = BatchJobKeyRotateFlags::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.filter.kms_key_id, "key-of-the-rotation");
    assert_eq!(read.filter.tags.len(), 1, "the tag rules of the rotation survive the record");
    assert_eq!(read.filter.metadata[0].value, "image/*");
}

#[test]
fn every_rule_of_a_rotation_filter_is_marshaled_and_read_back() {
    let rule = filter();

    let bytes = rule.marshal_msg(Vec::new()).expect("the encoding of a filter cannot fail");

    let mut read = BatchKeyRotateFilter::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.newer_than, rule.newer_than, "the age bounds of the filter are durations of nanoseconds");
    assert_eq!(read.older_than, rule.older_than);
    assert_eq!(read.created_after.unix(), 1_600_000_000, "a creation date is read back as the instant it was written");
    assert_eq!(read.created_before.unix_nanos(), 1_700_000_000_000_000_250, "and keeps the fraction of the second it carried");
    assert_eq!(read.tags[0].key, "class");
    assert_eq!(read.metadata[0].key, "content-type");
    assert_eq!(read.kms_key_id, "key-of-the-rotation");
}

#[test]
fn the_notification_endpoint_of_a_key_rotation_is_marshaled_and_read_back() {
    let notify = BatchKeyRotateNotification { endpoint: "https://notify.example.com/batch".to_string(), token: "Bearer-xyz".to_string() };

    let bytes = notify.marshal_msg(Vec::new()).expect("the encoding of a notification cannot fail");
    assert_eq!(bytes, notify.encode_msg(Vec::new()));

    let mut read = BatchKeyRotateNotification::default();
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.endpoint, "https://notify.example.com/batch");
    assert_eq!(read.token, "Bearer-xyz");
}

#[test]
fn a_notification_without_an_endpoint_reads_back_empty() {
    let bytes = BatchKeyRotateNotification::default().encode_msg(Vec::new());

    let mut read = BatchKeyRotateNotification { endpoint: "stale".to_string(), token: "stale".to_string() };
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert!(read.endpoint.is_empty() && read.token.is_empty(), "an empty record clears what the reader held before it");
}

#[test]
fn a_notification_cut_short_is_refused_with_the_field_it_stopped_in() {
    let bytes = BatchKeyRotateNotification { endpoint: "https://notify.example.com/batch".to_string(), token: "Bearer-xyz".to_string() }.encode_msg(Vec::new());

    let mut read = BatchKeyRotateNotification::default();
    let error = read.unmarshal_msg(&bytes[..bytes.len() / 2]).unwrap_err();
    assert!(error.to_string().contains("Endpoint"), "the reader says which field of the notification it could not finish: {error}");
}