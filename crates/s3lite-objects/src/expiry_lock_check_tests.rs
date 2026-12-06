//! Whether a set keeps a version whose expiry the pools approved: a pending purge always keeps it, and the approved hold or
//! retention replaces what the set reads only when it is strictly newer (and a compliance retention is never weakened).
use super::*;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::replication;
use crate::internal::http as xhttp;

const REPLICATION: &str = "<ReplicationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Rule><ID>all</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Enabled</Status></DeleteReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:s3lite:replication::6b9f2c1e-7a53-4f0e-9a41-0d2c3b4a5f60:photos</Bucket></Destination></Rule></ReplicationConfiguration>";
const OLD: &str = "2026-01-01T00:00:00Z";
const NEW: &str = "2026-02-01T00:00:00Z";

fn retention() -> objectlock::Retention {
    objectlock::Retention { lock_enabled: true, ..Default::default() }
}

fn object(metadata: &[(&str, &str)]) -> ObjectInfo {
    ObjectInfo { bucket: "bkt".into(), name: "obj".into(), user_defined: metadata.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect(), ..Default::default() }
}

fn refused(goi: &ObjectInfo, approved: &ObjectLockState) -> bool {
    checked_expiry_refused(&lifecycle::Lifecycle::default(), &retention(), &None, goi, approved)
}

#[test]
fn a_version_with_a_pending_purge_is_always_kept() {
    let config = replication::parse_config(&mut REPLICATION.as_bytes()).expect("a replication configuration");
    let mut pending = object(&[]);
    pending.version_purge_status = replication::VersionPurgeStatusType("PENDING".into());
    assert!(checked_expiry_refused(&lifecycle::Lifecycle::default(), &retention(), &Some(config), &pending, &ObjectLockState::default()));
    assert!(!refused(&object(&[]), &ObjectLockState::default()), "nothing protects an object that has no hold and no retention");
}

#[test]
fn an_approved_hold_replaces_the_one_the_set_reads_only_when_it_is_strictly_newer() {
    let stamp = format!("{RESERVED_METADATA_PREFIX}{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP}");
    let hold = |status: &str, at: &str| ObjectLockState { legal_hold: status.into(), legal_hold_timestamp: at.into(), ..Default::default() };
    let local_off = object(&[(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD, "OFF"), (&stamp, OLD)]);
    assert!(refused(&local_off, &hold("ON", NEW)), "the newer approved hold stands");
    assert!(!refused(&local_off, &hold("ON", OLD)), "the same time orders nothing");
    let local_on = object(&[(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON"), (&stamp, NEW)]);
    assert!(refused(&local_on, &hold("OFF", OLD)), "the hold the set reads is newer than the approval");
}

#[test]
fn an_approved_retention_is_taken_when_it_is_newer_and_does_not_weaken_a_compliance_retention() {
    let stamp = format!("{RESERVED_METADATA_PREFIX}{OBJECT_LOCK_RETENTION_TIMESTAMP}");
    let until = "2999-01-01T00:00:00Z";
    let approved = |mode: &str, at: &str| ObjectLockState { mode: mode.into(), retain_until: until.into(), retention_timestamp: at.into(), ..Default::default() };
    let local = object(&[(xhttp::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"), (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2000-01-01T00:00:00Z"), (&stamp, OLD)]);
    assert!(refused(&local, &approved("COMPLIANCE", NEW)), "the newer retention is in force until 2999");
    assert!(!refused(&local, &approved("COMPLIANCE", OLD)), "an older or equal revision is not taken");
    let compliance = object(&[(xhttp::AMZ_OBJECT_LOCK_MODE, "COMPLIANCE"), (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, until), (&stamp, OLD)]);
    assert!(refused(&compliance, &approved("GOVERNANCE", NEW)), "a compliance retention is not weakened by a newer governance one");
}

#[test]
fn a_lock_revision_without_a_time_never_supersedes_the_state_the_set_reads() {
    const STORED: &str = "2026-01-15T00:00:00Z";

    assert!(!lock_revision_newer("", STORED), "an approval with no revision cannot replace the stored one");
    assert!(!lock_revision_newer(STORED, ""), "a stored state with no revision is not compared away");
    assert!(!lock_revision_newer("not a timestamp", STORED), "an unreadable revision orders nothing");
    assert!(lock_revision_newer("2026-01-16T00:00:00Z", STORED));
}
