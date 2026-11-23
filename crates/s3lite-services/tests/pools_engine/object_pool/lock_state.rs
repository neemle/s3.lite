//! The Object Lock and replication state of the copies of a version in several pools: which revision is the newest.
use s3lite_pools::{lifecycle_lock_state, lock_revision_newer};
use s3lite_pools::erasure_server_pool_lifecycle::{
    lock_revisions_ordered, newest_lock_state, replication_states_agree, set_lifecycle_lock_state,
};
use s3lite_ports::cmd::engine_vocab::ObjectLockState;
use s3lite_service_core::internal;
use s3lite_service_core::cmd::{PoolObjInfo, lock_revision_time};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::replication::{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP, OBJECT_LOCK_RETENTION_TIMESTAMP};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::bucket::replication::{StatusType, VersionPurgeStatusType};
use std::collections::HashMap;

fn copy(pool: usize, user_defined: &[(&str, &str)]) -> PoolObjInfo {
    PoolObjInfo { index: pool, obj_info: ObjectInfo { user_defined: user_defined.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }, err: None }
}

fn reserved(name: &str) -> String {
    format!("{RESERVED_METADATA_PREFIX}{name}")
}

#[test]
fn only_a_valid_timestamp_orders_a_lock_revision() {
    let (parsed, valid) = lock_revision_time("2026-03-01T10:00:00Z");
    assert!(valid);
    assert_eq!(parsed.to_rfc3339_nano(), "2026-03-01T10:00:00Z");
    assert!(!lock_revision_time("").1);
    assert!(!lock_revision_time("yesterday").1);
    assert!(!lock_revision_time("0001-01-01T00:00:00Z").1, "the zero time orders nothing");

    assert!(lock_revision_newer("2026-03-02T00:00:00Z", "2026-03-01T00:00:00Z"));
    assert!(!lock_revision_newer("2026-03-01T00:00:00Z", "2026-03-01T00:00:00Z"), "equal revisions do not supersede");
    assert!(!lock_revision_newer("2026-03-01T00:00:00Z", "2026-03-02T00:00:00Z"));
    assert!(!lock_revision_newer("", "2026-03-01T00:00:00Z"));
    assert!(!lock_revision_newer("2026-03-02T00:00:00Z", "garbage"));
}

#[test]
fn the_lock_state_of_metadata_reads_a_lowercase_key_before_its_canonical_form() {
    let mode = objectlock::AMZ_OBJECT_LOCK_MODE;
    let hold = objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD;
    let stamp = reserved(OBJECT_LOCK_RETENTION_TIMESTAMP);
    let metadata: HashMap<String, String> = HashMap::from([
        (mode.to_lowercase(), "COMPLIANCE".to_string()),
        (mode.to_string(), "GOVERNANCE".to_string()),
        (hold.to_string(), "ON".to_string()),
        (stamp.clone(), "2026-03-01T00:00:00Z".to_string()),
    ]);
    let state = lifecycle_lock_state(&metadata);
    assert_eq!(state.mode, "COMPLIANCE", "the lowercase key wins");
    assert_eq!(state.legal_hold, "ON", "the canonical key is used when there is no lowercase one");
    assert_eq!(state.retention_timestamp, "2026-03-01T00:00:00Z");
    assert_eq!(state.retain_until, "");
    assert_eq!(lifecycle_lock_state(&HashMap::new()).mode, "");
}

#[test]
fn a_lock_state_is_written_in_lowercase_keys_and_only_where_there_is_something_to_say() {
    let state = ObjectLockState { mode: "GOVERNANCE".to_string(), retain_until: "2030-01-01T00:00:00Z".to_string(), legal_hold: String::new(), ..Default::default() };
    let mut metadata: HashMap<String, String> = HashMap::from([(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), "ON".to_string())]);
    set_lifecycle_lock_state(&mut metadata, &state);
    assert_eq!(metadata[&objectlock::AMZ_OBJECT_LOCK_MODE.to_lowercase()], "GOVERNANCE");
    assert_eq!(metadata[&objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_lowercase()], "2030-01-01T00:00:00Z");
    assert_eq!(metadata[&objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_lowercase()], "", "an existing key is overwritten by the empty value");
    assert!(!metadata.contains_key(&reserved(OBJECT_LOCK_RETENTION_TIMESTAMP).to_lowercase()), "an empty value with no key is not written");

    let mut lowercase_only: HashMap<String, String> = HashMap::from([(objectlock::AMZ_OBJECT_LOCK_MODE.to_lowercase(), "COMPLIANCE".to_string())]);
    set_lifecycle_lock_state(&mut lowercase_only, &ObjectLockState::default());
    assert_eq!(lowercase_only[&objectlock::AMZ_OBJECT_LOCK_MODE.to_lowercase()], "");
}

#[test]
fn copies_agree_on_the_lock_state_or_carry_distinct_valid_revisions() {
    let hold = objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_lowercase();
    let hold_stamp = reserved(OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP).to_lowercase();
    let mode = objectlock::AMZ_OBJECT_LOCK_MODE.to_lowercase();
    let first = copy(0, &[(&hold, "ON"), (&hold_stamp, "2026-03-01T00:00:00Z")]);
    let same = copy(1, &[(&hold, "ON"), (&hold_stamp, "2026-03-01T00:00:00Z")]);
    assert!(lock_revisions_ordered(&[first.clone(), same.clone()]), "equal revisions agree");
    assert!(lock_revisions_ordered(&[first.clone()]));

    let newer = copy(1, &[(&hold, "OFF"), (&hold_stamp, "2026-03-02T00:00:00Z")]);
    assert!(lock_revisions_ordered(&[first.clone(), newer.clone()]), "distinct valid timestamps order the revisions");
    let unstamped = copy(1, &[(&hold, "OFF")]);
    assert!(!lock_revisions_ordered(&[first.clone(), unstamped]), "a revision without a timestamp cannot be ordered");
    let clash = copy(1, &[(&hold, "OFF"), (&hold_stamp, "2026-03-01T00:00:00Z")]);
    assert!(!lock_revisions_ordered(&[first.clone(), clash]), "two values with one timestamp cannot be ordered");
    let governed = copy(1, &[(&hold, "ON"), (&hold_stamp, "2026-03-01T00:00:00Z"), (&mode, "GOVERNANCE")]);
    assert!(!lock_revisions_ordered(&[first, governed]), "a retention that one copy lacks cannot be ordered either");
    assert_eq!(newest_lock_state(&[copy(0, &[(&hold, "ON"), (&hold_stamp, "2026-03-01T00:00:00Z")]), newer]).legal_hold, "OFF");
}

#[test]
fn copies_agree_on_the_replication_state_when_status_and_purge_state_match() {
    let plain = |status: &str, purge: &str, internal: &str| PoolObjInfo { index: 0, obj_info: ObjectInfo { replication_status_internal: internal.to_string(), version_purge_status_internal: purge.to_string(), replication_status: StatusType(status.to_string()), ..Default::default() }, err: None };
    let one = plain("COMPLETED", "", "arn1=COMPLETED;arn2=COMPLETED;");
    assert!(replication_states_agree(&[one.clone()]));
    assert!(replication_states_agree(&[one.clone(), plain("COMPLETED", "", "arn2=COMPLETED;arn1=COMPLETED;")]), "the order of the targets does not matter");
    assert!(!replication_states_agree(&[one.clone(), plain("PENDING", "", "arn1=COMPLETED;arn2=COMPLETED;")]));
    assert!(!replication_states_agree(&[one.clone(), plain("COMPLETED", "", "arn1=COMPLETED;arn2=FAILED;")]));
    assert!(!replication_states_agree(&[one.clone(), plain("COMPLETED", "arn1=PENDING;", "arn1=COMPLETED;arn2=COMPLETED;")]));
    let mut purged = one.clone();
    purged.obj_info.version_purge_status = VersionPurgeStatusType("PENDING".to_string());
    assert!(!replication_states_agree(&[one, purged]));
}
