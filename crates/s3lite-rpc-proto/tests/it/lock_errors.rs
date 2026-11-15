//! Sentinel errors of the lock REST server (go-src cmd/lock-rest-server-common.go): their texts travel to peers.
use s3lite_gostd::vendor::errors;
use s3lite_rpc_proto::cmd::*;

#[test]
fn lock_sentinel_texts_are_the_go_texts() {
    assert_eq!(errLockConflict.to_string(), "lock conflict");
    assert_eq!(errLockNotInitialized.to_string(), "lock not initialized");
    assert_eq!(errLockNotFound.to_string(), "lock not found");
}

#[test]
fn lock_sentinels_match_themselves_after_a_trip_through_anyhow() {
    let err: anyhow::Error = errLockNotFound.into();
    assert!(errors::Is(&err, &errLockNotFound));
    assert!(!errors::Is(&err, &errLockConflict));
    assert!(!errors::Is(&err, &errLockNotInitialized));
}
