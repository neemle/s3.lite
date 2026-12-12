//! Entries that ask for one header, and the entries a collision left in the spelling of the volume: one product-spelled value
//! answers, the same one every time, and no reply carries the spelling of another server.
use super::api_headers::user_defined_headers;
use s3lite_kernel::domain::kernel::vendor::{Vendor, DEFAULT_VENDOR};
use std::collections::HashMap;

fn older() -> Vendor {
    Vendor::new("older").unwrap()
}

/// What `read` gives back for the three keys of the collision fixture (types/tests/user_metadata_namespace.rs).
fn collision() -> Vec<(String, String)> {
    [("x-s3lite-meta-a", "product"), ("X-S3lite-Meta-a", "canonical"), ("x-older-meta-a", "older")].map(|(key, value)| (key.to_string(), value.to_string())).to_vec()
}

fn sent(vendor: &Vendor, entries: &[(String, String)]) -> Vec<(String, String)> {
    user_defined_headers(vendor, entries.iter().map(|(key, value)| (key, value)))
}

#[test]
fn one_product_spelled_value_answers_and_no_other_spelling_is_sent() {
    assert_eq!(sent(&older(), &collision()), vec![("x-s3lite-meta-a".to_string(), "canonical".to_string())]);
}

#[test]
fn the_answer_does_not_depend_on_the_order_the_entries_come() {
    let mut entries = collision();
    for _ in 0..3 {
        entries.rotate_left(1);
        assert_eq!(sent(&older(), &entries), sent(&older(), &collision()));
        let map: HashMap<String, String> = entries.iter().cloned().collect();
        assert_eq!(user_defined_headers(&older(), map.iter()), sent(&older(), &collision()));
    }
}

#[test]
fn the_spelling_of_the_volume_is_a_name_like_any_other_on_the_native_one() {
    let native = Vendor::new(DEFAULT_VENDOR).unwrap();
    let entries = vec![("x-older-meta-a".to_string(), "kept".to_string())];
    assert_eq!(sent(&native, &entries), vec![("x-older-meta-a".to_string(), "kept".to_string())], "not the spelling of this volume");
    assert_eq!(sent(&older(), &entries), Vec::new(), "the spelling of this volume, with nothing to answer for");
}

#[test]
fn headers_of_other_entries_are_sent_as_they_were() {
    let entries = vec![("Content-Type".to_string(), "text/plain".to_string()), ("x-amz-meta-b".to_string(), "b".to_string())];
    let mut got = sent(&older(), &entries);
    got.sort();
    assert_eq!(got, vec![("Content-Type".to_string(), "text/plain".to_string()), ("x-amz-meta-b".to_string(), "b".to_string())]);
}
