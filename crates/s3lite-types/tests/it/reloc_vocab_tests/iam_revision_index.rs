use s3lite_types::reloc::iam::IamRevisionIndex;
use s3lite_time::Timestamp;
use std::time::Duration;

const USER_PATH: &str = "config/iam/users/alice/identity.json";

fn live(updated: &str) -> Vec<u8> {
    format!(r#"{{"updatedAt":"{updated}"}}"#).into_bytes()
}

fn revoked(updated: &str, before: &str) -> Vec<u8> {
    format!(r#"{{"updatedAt":"{updated}","revokedBefore":"{before}"}}"#).into_bytes()
}

fn deleted(updated: &str) -> Vec<u8> {
    format!(r#"{{"deleted":true,"updatedAt":"{updated}"}}"#).into_bytes()
}

#[test]
fn a_floor_remembers_how_fresh_a_live_record_was_even_when_nothing_is_tracked() {
    let index = IamRevisionIndex::default();
    index.observe(USER_PATH, &deleted("2024-01-01T00:00:00Z"));
    index.observe(USER_PATH, &live("2024-03-01T00:00:00Z"));
    assert_eq!(index.count(), 0, "a newer live record ends the deletion and leaves a floor");
    index.observe(USER_PATH, &live("2024-04-01T00:00:00Z"));
    index.observe(USER_PATH, &deleted("2024-03-15T00:00:00Z"));
    assert_eq!(index.count(), 0, "the floor moved up to the newest live record: the older deletion is stale");
    index.observe(USER_PATH, &deleted("2024-05-01T00:00:00Z"));
    assert_eq!(index.count(), 1);
}

#[test]
fn a_live_record_with_the_time_of_a_deletion_does_not_undelete() {
    let index = IamRevisionIndex::default();
    index.observe(USER_PATH, &deleted("2024-01-01T00:00:00Z"));
    index.observe(USER_PATH, &live("2024-01-01T00:00:00Z"));
    assert!(index.get(USER_PATH).deleted, "the deletion wins a tie");
}

#[test]
fn a_newer_live_record_keeps_the_revocation_of_the_one_before() {
    let index = IamRevisionIndex::default();
    index.observe(USER_PATH, &revoked("2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z"));
    index.observe(USER_PATH, &live("2024-03-01T00:00:00Z"));
    assert_eq!(index.count(), 1, "a revocation is not undone by a newer record");
}

#[test]
fn a_deletion_replaces_a_revocation_that_it_follows() {
    let index = IamRevisionIndex::default();
    index.observe(USER_PATH, &revoked("2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z"));
    let before = index.digest();
    index.observe(USER_PATH, &deleted("2024-01-02T00:00:00Z"));
    assert_ne!(index.digest(), before);
    let tracked = index.get(USER_PATH);
    assert!(tracked.deleted);
    assert_eq!(tracked.revoked_before, Timestamp::parse_rfc3339("2024-02-01T00:00:00Z").unwrap(), "the revocation is kept");
}

#[test]
fn a_deletion_of_the_same_moment_replaces_a_revocation() {
    let index = IamRevisionIndex::default();
    index.observe(USER_PATH, &revoked("2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z"));
    index.observe(USER_PATH, &deleted("2024-01-01T00:00:00Z"));
    assert!(index.get(USER_PATH).deleted, "a record that differs in being deleted is news, whatever its time");
}

#[test]
fn the_snapshot_drops_the_tombstones_that_have_expired_since() {
    let index = IamRevisionIndex::default();
    let expires = (Timestamp::now() + Duration::from_millis(600)).to_rfc3339();
    index.observe(USER_PATH, format!(r#"{{"deleted":true,"updatedAt":"2024-01-01T00:00:00Z","expiresAt":"{expires}"}}"#).as_bytes());
    index.observe("config/iam/users/bob/identity.json", &deleted("2024-01-01T00:00:00Z"));
    assert_eq!(index.snapshot().len(), 2, "nothing has expired yet");
    std::thread::sleep(Duration::from_millis(900));
    let snapshot = index.snapshot();
    assert_eq!(snapshot.keys().collect::<Vec<_>>(), ["config/iam/users/bob/identity.json"]);
    assert_eq!(index.count(), 1, "the expired tombstone is gone from the index itself");
}
