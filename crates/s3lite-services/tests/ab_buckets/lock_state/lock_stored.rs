use crate::prelude::*;
use s3lite_services::internal::bucket::object::lock as objectlock;
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use crate::lock_state::an_then::{fields, metadata_of, moment, state};
use crate::lock_state::constants::{FUTURE, PAST, STAMP_NEW, STAMP_OLD};
use crate::lock_state::seen::Seen;

#[test]
fn reconciling_under_the_lock_puts_back_a_stored_value_that_is_not_older() {
    // the incoming update is newer and nothing is weakened: it stays
    let mut metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_NEW, "ON", STAMP_NEW));
    reconcile_stored_object_lock(&mut metadata, state("GOVERNANCE", PAST, STAMP_OLD, "OFF", STAMP_OLD));
    assert_eq!(metadata[&mode_key()], "GOVERNANCE");
    assert_eq!(metadata[&retain_until_key()], FUTURE);
    assert_eq!(metadata[&legal_hold_key()], "ON");

    // the stored update is newer: it replaces the incoming one, a stored removal clears the incoming value
    let mut metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_OLD, "ON", STAMP_OLD));
    reconcile_stored_object_lock(&mut metadata, state("", "", STAMP_NEW, "OFF", STAMP_NEW));
    assert!(!metadata.contains_key(&mode_key()));
    assert_eq!(metadata[&retention_timestamp_key()], STAMP_NEW);
    assert_eq!(metadata[&legal_hold_key()], "OFF");

    // an unexpired compliance lock is not weakened even by a newer update
    let mut metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_NEW, "", ""));
    reconcile_stored_object_lock(&mut metadata, state("COMPLIANCE", FUTURE, STAMP_OLD, "", ""));
    assert_eq!(metadata[&mode_key()], "COMPLIANCE");

    // an incoming update without a legal hold keeps the stored hold
    let mut metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_NEW, "", ""));
    reconcile_stored_object_lock(&mut metadata, state("", "", "", "ON", STAMP_OLD));
    assert_eq!(metadata[&legal_hold_key()], "ON");
}

fn lookup(result: impl Fn() -> Result<ObjectInfo> + Send + Sync + 'static, seen: Seen) -> GetObjectInfoFn {
    Arc::new(move |_ctx: Ctx, bucket: String, object: String, options: ObjectOptions| -> BoxFuture<'static, Result<ObjectInfo>> {
        seen.lock().unwrap().push((bucket, object, options.version_id.clone(), options.replication_request));
        let outcome = result();
        Box::pin(async move { outcome })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lock_stored_on_a_replica_destination_is_read_for_the_addressed_version() {
    let seen: Seen = Default::default();
    let stored_metadata = metadata_of(&state("GOVERNANCE", FUTURE, STAMP_OLD, "ON", STAMP_NEW));
    let found = lookup(move || Ok(ObjectInfo { user_defined: stored_metadata.clone(), ..Default::default() }), seen.clone());
    let ctx = Ctx::background();
    let lock = replica_stored_lock(&ctx, &found, "bucket", "key", "v1").await.unwrap();
    assert_eq!((lock.mode.as_str(), lock.legal_hold.as_str()), ("GOVERNANCE", "ON"));
    assert_eq!(seen.lock().unwrap()[0], ("bucket".to_string(), "key".to_string(), "v1".to_string(), true));

    // a missing object or version is the first write of the version
    let no_object = lookup(|| Err(Error::new(ObjectNotFound::default())), Default::default());
    assert_eq!(fields(&replica_stored_lock(&ctx, &no_object, "bucket", "key", "").await.unwrap()), fields(&ObjectLockState::default()));
    let no_version = lookup(|| Err(Error::new(VersionNotFound::default())), Default::default());
    assert_eq!(replica_stored_object_info(&ctx, &no_version, "bucket", "key", "v").await.unwrap().name, "");

    // any other failure fails the write instead of ordering against a state that was not read
    let broken = lookup(|| Err(anyhow!("read timed out")), Default::default());
    assert!(replica_stored_lock(&ctx, &broken, "bucket", "key", "").await.err().expect("a failed read fails the write").to_string().contains("read timed out"));
}

#[test]
fn the_keys_of_the_lock_state_are_the_lower_case_headers_and_the_reserved_stamps() {
    assert_eq!(mode_key(), "x-amz-object-lock-mode");
    assert_eq!(retain_until_key(), "x-amz-object-lock-retain-until-date");
    assert_eq!(legal_hold_key(), "x-amz-object-lock-legal-hold");
    assert!(retention_timestamp_key().starts_with(RESERVED_METADATA_PREFIX_LOWER));
    assert!(legal_hold_timestamp_key().starts_with(RESERVED_METADATA_PREFIX_LOWER));
    assert_ne!(retention_timestamp_key(), legal_hold_timestamp_key());
    assert!(Timestamp::zero().is_zero());
    assert!(!moment(1).is_zero());
}

#[test]
fn retention_is_active_until_the_deadline_and_only_in_the_two_modes() {
    let until = objectlock::RetentionDate { time: Some(moment(2_000_000_000)) };
    let governance = objectlock::ObjectRetention { mode: objectlock::RetMode("GOVERNANCE".into()), retain_until_date: until.clone(), ..Default::default() };
    assert!(retention_active_at(&governance, moment(1_900_000_000)));
    assert!(!retention_active_at(&governance, moment(2_100_000_000)));
    let none = objectlock::ObjectRetention { mode: objectlock::RetMode(String::new()), retain_until_date: until, ..Default::default() };
    assert!(!retention_active_at(&none, moment(1_900_000_000)));
    let ctx = Ctx::background();
    assert!(!retention_protects(&ctx, &none));
    let forever = objectlock::ObjectRetention { mode: objectlock::RetMode("COMPLIANCE".into()), retain_until_date: objectlock::RetentionDate { time: Some(Timestamp::parse_rfc3339(FUTURE).unwrap()) }, ..Default::default() };
    assert!(retention_protects(&ctx, &forever));
    let over = objectlock::ObjectRetention { mode: objectlock::RetMode("COMPLIANCE".into()), retain_until_date: objectlock::RetentionDate { time: Some(Timestamp::parse_rfc3339(PAST).unwrap()) }, ..Default::default() };
    assert!(!retention_protects(&ctx, &over));
}

#[test]
fn a_version_that_cannot_be_read_because_there_is_nothing_to_protect_is_recognised() {
    assert!(is_not_found_or_marker(&Error::new(ObjectNotFound::default())));
    assert!(is_not_found_or_marker(&Error::new(VersionNotFound::default())));
    assert!(is_not_found_or_marker(&Error::new(MethodNotAllowed::default())));
    assert!(!is_not_found_or_marker(&anyhow!("disk gone")));
}
