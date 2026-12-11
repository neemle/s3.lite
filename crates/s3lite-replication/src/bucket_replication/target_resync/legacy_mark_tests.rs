//! The legacy reset mark of a replication target, read in the spelling the server that wrote the volume stored it in.
use super::*;
use super::tests::{ARN, next_day_cutoff, object_with};
use crate::internal::http as xhttp;

#[path = "../../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;

#[test]
fn the_reset_mark_of_the_original_server_is_read_in_the_spelling_it_stored() {
    let compat = vendor_fixture::compat_vendor();
    let original_key = format!("{}Replication-Reset-Status", compat.header_prefix_canonical());
    let mut old = object_with(None, 10);
    old.user_defined.insert(original_key, "2024;reset-0".to_string());
    let decide = |vendor, reset: &str| resync_target_for(vendor, &old, ARN, reset, next_day_cutoff(), &replication::COMPLETED).replicate;

    assert!(decide(&compat, "reset-1"), "an older mark is reset by a newer reset");
    assert!(!decide(&compat, "reset-0"), "the same reset is done");
    // under the product's own profile the mark of the original is no mark: the object counts as never replicated
    assert!(decide(&s3lite_kernel::domain::kernel::vendor::Vendor::default(), "reset-0"));
}

#[test]
fn the_reset_mark_of_the_native_volume_is_read_under_a_compatibility_profile_and_the_target_mark_comes_first() {
    let compat = vendor_fixture::compat_vendor();
    // a profile that fell back to the native volume finds the mark the product stored there
    let mut native = object_with(None, 10);
    native.user_defined.insert(xhttp::SRV_REPLICATION_RESET_STATUS.to_string(), "2024;reset-1".to_string());
    let decide = |object: &ObjectInfo, reset: &str| resync_target_for(&compat, object, ARN, reset, next_day_cutoff(), &replication::COMPLETED).replicate;
    assert!(!decide(&native, "reset-1"), "the same reset is done: the completed version is not queued again");
    assert!(decide(&native, "reset-2"), "a newer reset asks for it");
    // the mark kept for the target wins over both legacy marks
    let mut both = object_with(Some("2024;reset-2"), 10);
    both.user_defined.insert(xhttp::SRV_REPLICATION_RESET_STATUS.to_string(), "2024;reset-1".to_string());
    assert!(!decide(&both, "reset-2"));
}
