//! Upstream #217 (DOS-87): the receiver-side purge barrier for delete markers. These pin the pure decisions:
//! which requests the barrier can reject, which results it records, the record layout and when the sweeper
//! verifies, keeps or reclaims a record.
#![allow(non_snake_case)]
use s3lite_ports::cmd::ObjectOptions;
use s3lite_services::cmd::*;
use s3lite_types::cmd::ObjectInfo;
use s3lite_services::internal::bucket::replication;

const V: &str = "5d9e1e0a-2c54-4b9f-a0a3-0b7a2f6f3a11";
const DAY: i64 = 24 * 3600 * 1_000_000_000;

fn creation() -> ObjectOptions {
    ObjectOptions { ReplicationRequest: true, DeleteMarker: true, VersionID: V.into(), ..Default::default() }
}

#[test]
fn only_a_replicated_marker_creation_with_an_addressable_version_can_be_rejected() {
    assert!(creationBarred(&creation()));
    let mut o = creation();
    o.ReplicationRequest = false;
    assert!(!creationBarred(&o), "a client cannot name a marker version; the barrier is for replication only");
    let mut o = creation();
    o.DeleteMarker = false;
    assert!(!creationBarred(&o), "a replicated purge is not a creation");
    let mut o = creation();
    o.VersionID = String::new();
    assert!(!creationBarred(&o));
    o.VersionID = nullVersionID.to_string();
    assert!(!creationBarred(&o), "the null version ID is reused by later null markers");
}

#[test]
fn only_the_physical_removal_of_a_marker_is_recorded() {
    let marker = ObjectInfo { DeleteMarker: true, ..Default::default() };
    assert!(recordsPurge(true, &marker));
    assert!(!recordsPurge(false, &marker), "not a purge request");
    assert!(!recordsPurge(true, &ObjectInfo::default()), "a data version carries no marker to resurrect");
    let pending = ObjectInfo { DeleteMarker: true, VersionPurgeStatus: replication::VersionPurgePending.clone(), ..Default::default() };
    assert!(!recordsPurge(true, &pending), "a purge still waiting for its replication has removed nothing yet");
    let failed = ObjectInfo { DeleteMarker: true, VersionPurgeStatus: replication::VersionPurgeFailed.clone(), ..Default::default() };
    assert!(!recordsPurge(true, &failed));
    let complete = ObjectInfo { DeleteMarker: true, VersionPurgeStatus: replication::VersionPurgeComplete.clone(), ..Default::default() };
    assert!(recordsPurge(true, &complete), "the finalizing delete of a replicated purge removes the marker");
}

#[test]
fn a_record_lives_under_the_system_prefix_of_its_bucket_with_the_object_name_hashed() {
    let p = purgeRecordPath("b1", "dir/ob ject", V);
    assert!(p.starts_with(&purgeRecordPrefix("b1")), "{p}");
    assert!(p.ends_with(&format!("/{V}")), "{p}");
    assert_eq!(purgeRecordPrefix("b1"), "buckets/b1/.purged-markers/");
    assert_ne!(p, purgeRecordPath("b1", "dir/other", V));
    assert_ne!(p, purgeRecordPath("b2", "dir/ob ject", V));
    assert_ne!(p, purgeRecordPath("b1", "dir/ob ject", "5d9e1e0a-2c54-4b9f-a0a3-0b7a2f6f3a12"));
    assert!(!p.contains("ob ject"), "the name is hashed, not stored in the path");
}

#[test]
fn a_record_round_trips_and_a_damaged_one_is_an_error() {
    let r = purgeRecord::new("o", V, 42);
    assert!(!r.confirmed);
    assert_eq!(purgeRecord::decode(&r.encode()).unwrap(), r);
    assert!(purgeRecord::decode(b"not json").is_err());
}

#[test]
fn an_unconfirmed_record_is_verified_never_reclaimed_by_time() {
    let r = purgeRecord::new("o", V, 0);
    assert_eq!(r.action(1), sweepAction::Verify);
    assert_eq!(r.action(10 * 365 * DAY), sweepAction::Verify, "a heal that has not converged keeps its record");
}

#[test]
fn a_confirmed_record_is_kept_for_the_retention_and_then_reclaimed() {
    let mut r = purgeRecord::new("o", V, 1_000);
    r.confirmed = true;
    assert_eq!(r.action(1_000 + 29 * DAY), sweepAction::Keep);
    assert_eq!(r.action(1_000 + 31 * DAY), sweepAction::Reclaim);
}

#[test]
fn a_target_without_a_replication_configuration_still_records_a_purge_it_received() {
    assert!(keepsBarrier(true, false), "a configured bucket records its own purges");
    assert!(keepsBarrier(false, true), "the receiver of a replicated purge is the side a late creation arrives at");
    assert!(!keepsBarrier(false, false), "an unreplicated bucket pays nothing");
}
