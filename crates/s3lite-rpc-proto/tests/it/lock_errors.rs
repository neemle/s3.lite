//! Sentinel errors of the lock REST server (go-src cmd/lock-rest-server-common.go): their texts travel to peers.
use s3lite_gostd::vendor::errors;
use s3lite_rpc_proto::cmd::*;

#[test]
fn lock_sentinel_texts_are_the_go_texts() {
    assert_eq!(LockError::Conflict.to_string(), "lock conflict");
    assert_eq!(LockError::NotInitialized.to_string(), "lock not initialized");
    assert_eq!(LockError::NotFound.to_string(), "lock not found");
}

#[test]
fn lock_sentinels_match_themselves_after_a_trip_through_anyhow() {
    let err: anyhow::Error = LockError::NotFound.into();
    assert!(s3lite_errkit::has(&err, &LockError::NotFound));
    assert!(!s3lite_errkit::has(&err, &LockError::Conflict));
    assert!(!s3lite_errkit::has(&err, &LockError::NotInitialized));
}
