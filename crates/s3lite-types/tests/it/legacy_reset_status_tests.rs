use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_types::reloc::legacy_reset_status::{is_legacy_reset_status_key, legacy_reset_status, legacy_reset_status_key};
use std::collections::HashMap;

fn compat() -> Vendor {
    Vendor::new("older").unwrap()
}

#[test]
fn the_native_key_is_the_one_of_the_default_profile() {
    assert_eq!("X-S3lite-Replication-Reset-Status", legacy_reset_status_key(&Vendor::default()));
}

#[test]
fn the_mark_is_found_in_the_spelling_of_the_volume() {
    let compat = compat();
    let original = HashMap::from([("X-Older-Replication-Reset-Status".to_string(), "2024;a".to_string())]);
    let native = HashMap::from([("X-S3lite-Replication-Reset-Status".to_string(), "2024;b".to_string())]);
    assert_eq!(legacy_reset_status(&compat, &original).map(String::as_str), Some("2024;a"));
    assert_eq!(legacy_reset_status(&compat, &native).map(String::as_str), Some("2024;b"), "the native volume a profile fell back to");
    assert_eq!(legacy_reset_status(&Vendor::default(), &native).map(String::as_str), Some("2024;b"));
    assert_eq!(legacy_reset_status(&Vendor::default(), &original), None, "the product's profile has no mark of another name");
    assert_eq!(legacy_reset_status(&compat, &HashMap::new()), None);
}

#[test]
fn the_mark_of_either_spelling_is_never_a_response_header() {
    let compat = compat();
    for key in ["X-Older-Replication-Reset-Status", "x-older-replication-reset-status", "X-S3LITE-REPLICATION-RESET-STATUS", "x-s3lite-Replication-reset-status"] {
        assert!(is_legacy_reset_status_key(&compat, key), "{key}");
    }
    for key in ["X-Older-Replication-Reset-Status", "x-OLDER-replication-reset-status"] {
        assert!(!is_legacy_reset_status_key(&Vendor::default(), key), "{key}: the default profile has no such name");
    }
    for key in ["X-Other-Replication-Reset-Status", "X-Older-Replication-Reset-Statu", "Replication-Reset-Status", "x", "x-", "\u{e9}-replication-reset-status", "X-\u{e9}ler-Replication-Reset-Status", "etag"] {
        assert!(!is_legacy_reset_status_key(&compat, key), "{key}");
    }
}
