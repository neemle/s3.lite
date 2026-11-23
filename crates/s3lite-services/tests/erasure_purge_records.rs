//! Upstream #217 (DOS-87): the receiver-side purge barrier for delete markers. These pin the pure decisions:
//! which requests the barrier can reject, which results it records, the record layout and when the sweeper
//! verifies, keeps or reclaims a record.
use s3lite_ports::cmd::ObjectOptions;
use s3lite_pools::erasure_purge_records::{
    PurgeRecord, SweepAction, creation_barred, keeps_barrier, purge_record_path,
    purge_record_prefix, records_purge,
};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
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
use s3lite_types::cmd::ObjectInfo;
use s3lite_services::internal::bucket::replication;

const V: &str = "5d9e1e0a-2c54-4b9f-a0a3-0b7a2f6f3a11";
const DAY: i64 = 24 * 3600 * 1_000_000_000;

fn creation() -> ObjectOptions {
    ObjectOptions { replication_request: true, delete_marker: true, version_id: V.into(), ..Default::default() }
}

#[test]
fn only_a_replicated_marker_creation_with_an_addressable_version_can_be_rejected() {
    assert!(creation_barred(&creation()));
    let mut object_options = creation();
    object_options.replication_request = false;
    assert!(!creation_barred(&object_options), "a client cannot name a marker version; the barrier is for replication only");
    let mut object_options = creation();
    object_options.delete_marker = false;
    assert!(!creation_barred(&object_options), "a replicated purge is not a creation");
    let mut object_options = creation();
    object_options.version_id = String::new();
    assert!(!creation_barred(&object_options));
    object_options.version_id = NULL_VERSION_ID.to_string();
    assert!(!creation_barred(&object_options), "the null version ID is reused by later null markers");
}

#[test]
fn only_the_physical_removal_of_a_marker_is_recorded() {
    let marker = ObjectInfo { delete_marker: true, ..Default::default() };
    assert!(records_purge(true, &marker));
    assert!(!records_purge(false, &marker), "not a purge request");
    assert!(!records_purge(true, &ObjectInfo::default()), "a data version carries no marker to resurrect");
    let pending = ObjectInfo { delete_marker: true, version_purge_status: replication::VERSION_PURGE_PENDING.clone(), ..Default::default() };
    assert!(!records_purge(true, &pending), "a purge still waiting for its replication has removed nothing yet");
    let failed = ObjectInfo { delete_marker: true, version_purge_status: replication::VERSION_PURGE_FAILED.clone(), ..Default::default() };
    assert!(!records_purge(true, &failed));
    let complete = ObjectInfo { delete_marker: true, version_purge_status: replication::VERSION_PURGE_COMPLETE.clone(), ..Default::default() };
    assert!(records_purge(true, &complete), "the finalizing delete of a replicated purge removes the marker");
}

#[test]
fn a_record_lives_under_the_system_prefix_of_its_bucket_with_the_object_name_hashed() {
    let test_purge_record_path = purge_record_path("b1", "dir/ob ject", V);
    assert!(test_purge_record_path.starts_with(&purge_record_prefix("b1")), "{test_purge_record_path}");
    assert!(test_purge_record_path.ends_with(&format!("/{V}")), "{test_purge_record_path}");
    assert_eq!(purge_record_prefix("b1"), "buckets/b1/.purged-markers/");
    assert_ne!(test_purge_record_path, purge_record_path("b1", "dir/other", V));
    assert_ne!(test_purge_record_path, purge_record_path("b2", "dir/ob ject", V));
    assert_ne!(test_purge_record_path, purge_record_path("b1", "dir/ob ject", "5d9e1e0a-2c54-4b9f-a0a3-0b7a2f6f3a12"));
    assert!(!test_purge_record_path.contains("ob ject"), "the name is hashed, not stored in the path");
}

#[test]
fn a_record_round_trips_and_a_damaged_one_is_an_error() {
    let purge_record = PurgeRecord::new("o", V, 42);
    assert!(!purge_record.confirmed);
    assert_eq!(PurgeRecord::decode(&purge_record.encode()).unwrap(), purge_record);
    assert!(PurgeRecord::decode(b"not json").is_err());
}

#[test]
fn an_unconfirmed_record_is_verified_never_reclaimed_by_time() {
    let purge_record = PurgeRecord::new("o", V, 0);
    assert_eq!(purge_record.action(1), SweepAction::Verify);
    assert_eq!(purge_record.action(10 * 365 * DAY), SweepAction::Verify, "a heal that has not converged keeps its record");
}

#[test]
fn a_confirmed_record_is_kept_for_the_retention_and_then_reclaimed() {
    let mut purge_record = PurgeRecord::new("o", V, 1_000);
    purge_record.confirmed = true;
    assert_eq!(purge_record.action(1_000 + 29 * DAY), SweepAction::Keep);
    assert_eq!(purge_record.action(1_000 + 31 * DAY), SweepAction::Reclaim);
}

#[test]
fn a_target_without_a_replication_configuration_still_records_a_purge_it_received() {
    assert!(keeps_barrier(true, false), "a configured bucket records its own purges");
    assert!(keeps_barrier(false, true), "the receiver of a replicated purge is the side a late creation arrives at");
    assert!(!keeps_barrier(false, false), "an unreplicated bucket pays nothing");
}
