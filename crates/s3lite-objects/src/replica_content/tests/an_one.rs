use crate::*;
use crate::lookup_options;
use crate::internal::bucket::object::lock as objectlock;
use crate::replica_content::tests::same_that::{compliant, held, is_locked, multipart, ssec_object, verify};
use crate::replica_content::tests::constants::FAR_FUTURE;

#[tokio::test]
async fn an_object_is_not_the_same_when_it_is_multipart_on_one_side_only() {
    let parts = [1024, 2048];
    // The multipart marker of the encryption on one side only (the sizes agree, so the marker is what differs).
    let mut plain = ssec_object(3072);
    plain.e_tag = "abc-2".to_string();
    assert!(is_locked(&verify(&plain, &multipart(&parts, "abc-2"), b"c", b"c").await.0.unwrap_err()));
    assert!(is_locked(&verify(&multipart(&parts, "abc-2"), &plain, b"c", b"c").await.0.unwrap_err()));
    // The same marker, but one of them looks like a single-part upload by its ETag.
    let single = multipart(&parts, &"0123456789abcdef".repeat(2));
    assert!(is_locked(&verify(&single, &multipart(&parts, "abc-2"), b"c", b"c").await.0.unwrap_err()));
    assert!(is_locked(&verify(&multipart(&parts, "abc-2"), &single, b"c", b"c").await.0.unwrap_err()));
}

#[test]
fn the_lookup_options_address_the_null_version_unless_the_replica_names_one() {
    let options = lookup_options(&ObjectInfo::default());
    assert_eq!(options.version_id, NULL_VERSION_ID);
    assert!(options.no_lock && options.no_audit_log && options.replication_request);
    assert!(!options.versioned && !options.replica_lock_reconcile);
    let options = lookup_options(&ObjectInfo { version_id: "0b1c2d3e-0000-4000-8000-000000000001".to_string(), ..Default::default() });
    assert_eq!(options.version_id, "0b1c2d3e-0000-4000-8000-000000000001");
}

#[test]
fn the_retention_modes_these_tests_rely_on_are_the_ones_the_lock_reads() {
    // The metadata keys the tests write are the ones the stored state of a version is read from.
    let stored = compliant(FAR_FUTURE);
    let state = stored_object_lock_state(&stored.user_defined);
    assert_eq!(state.mode, objectlock::RET_COMPLIANCE.to_string());
    assert_eq!(state.retain_until, FAR_FUTURE);
    assert_eq!(stored_object_lock_state(&held().user_defined).legal_hold, "ON");
}
