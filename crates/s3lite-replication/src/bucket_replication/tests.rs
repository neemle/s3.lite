//! What the replication compares between a version of the source and the replica the target reports, and how it confirms that a
//! retention removed at the source is gone from the target.
use super::super::*;
use super::*;
use crate::internal::bucket::replication;
use crate::prelude::*;
use crate::s3_client as s3c;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

fn at(seconds: i64) -> Timestamp {
    Timestamp(chrono::DateTime::from_timestamp(seconds, 0).unwrap())
}

fn source() -> ObjectInfo {
    ObjectInfo { e_tag: "etag".to_string(), version_id: "v1".to_string(), size: 5, mod_time: at(1_700_000_000), content_type: "text/plain".to_string(), ..Default::default() }
}

fn replica() -> s3c::ObjectInfo {
    s3c::ObjectInfo { e_tag: "etag".to_string(), version_id: "v1".to_string(), size: 5, last_modified: at(1_700_000_000), content_type: "text/plain".to_string(), ..Default::default() }
}

fn action(source: &ObjectInfo, replica: &s3c::ObjectInfo) -> ReplicationAction {
    ReplicaComparison::new(source, replica, replication::OBJECT_REPLICATION_TYPE).action()
}

#[test]
fn a_replica_that_equals_the_source_needs_nothing_and_a_different_version_needs_a_full_copy() {
    assert_eq!(action(&source(), &replica()), REPLICATE_NONE);
    for change in [
        |replica: &mut s3c::ObjectInfo| replica.e_tag = "other".to_string(),
        |replica: &mut s3c::ObjectInfo| replica.version_id = "v2".to_string(),
        |replica: &mut s3c::ObjectInfo| replica.size = 6,
        |replica: &mut s3c::ObjectInfo| replica.is_delete_marker = true,
        |replica: &mut s3c::ObjectInfo| replica.last_modified = at(1_700_000_100),
    ] {
        let mut changed = replica();
        change(&mut changed);
        assert_eq!(action(&source(), &changed), REPLICATE_ALL);
    }
}

#[test]
fn a_replica_with_another_content_type_or_encoding_than_the_source_needs_the_metadata_only() {
    let mut other_type = replica();
    other_type.content_type = "application/json".to_string();
    assert_eq!(action(&source(), &other_type), REPLICATE_METADATA);

    // content encoding: absent, equal under either spelling of the header, and different
    let encoded = ObjectInfo { content_encoding: "gzip".to_string(), ..source() };
    assert_eq!(action(&encoded, &replica()), REPLICATE_METADATA);
    for header in ["Content-Encoding", "content-encoding"] {
        let mut same = replica();
        same.metadata.insert(header.to_string(), vec!["gzip".to_string()]);
        assert_eq!(action(&encoded, &same), REPLICATE_NONE, "{header}");
    }
    let mut different = replica();
    different.metadata.insert("Content-Encoding".to_string(), vec!["br".to_string()]);
    assert_eq!(action(&encoded, &different), REPLICATE_METADATA);
}

#[test]
fn a_replica_with_other_tags_than_the_source_needs_the_metadata_only() {
    // tags
    let tagged = ObjectInfo { user_tags: "color=blue".to_string(), ..source() };
    assert_eq!(action(&tagged, &replica()), REPLICATE_METADATA, "the replica has no tags");
    let mut same_tags = replica();
    same_tags.user_tag_count = 1;
    same_tags.user_tags.insert("color".to_string(), "blue".to_string());
    assert_eq!(action(&tagged, &same_tags), REPLICATE_NONE);
    same_tags.user_tags.insert("color".to_string(), "red".to_string());
    assert_eq!(action(&tagged, &same_tags), REPLICATE_METADATA, "the tags differ");
    let mut tagged_replica = replica();
    tagged_replica.user_tag_count = 2;
    assert_eq!(action(&source(), &tagged_replica), REPLICATE_METADATA, "the replica has tags the source has not");

    // the revision of the tags is not reported by a HEAD: a source that has one is always updated
    let mut with_timestamp = source();
    with_timestamp.user_defined.insert(format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}"), "2024-01-01T00:00:00Z".to_string());
    assert_eq!(action(&with_timestamp, &replica()), REPLICATE_METADATA);
}

#[test]
fn only_the_headers_the_replication_keeps_in_sync_are_compared_and_an_empty_lock_equals_none() {
    let mut with_color = source();
    with_color.user_defined.insert("X-Amz-Meta-Color".to_string(), "blue".to_string());
    with_color.user_defined.insert("X-Not-Compared".to_string(), "x".to_string());
    assert_eq!(action(&with_color, &replica()), REPLICATE_METADATA, "the replica lacks the user metadata");
    let mut same = replica();
    same.metadata.insert("x-amz-meta-color".to_string(), vec!["blue".to_string()]);
    assert_eq!(action(&with_color, &same), REPLICATE_NONE, "the names are compared without their case");
    same.metadata.insert("x-amz-meta-color".to_string(), vec!["blue".to_string(), "green".to_string()]);
    assert_eq!(action(&with_color, &same), REPLICATE_METADATA);

    let mut empty_lock = source();
    empty_lock.user_defined.insert("X-Amz-Object-Lock-Mode".to_string(), String::new());
    empty_lock.user_defined.insert("X-Amz-Object-Lock-Retain-Until-Date".to_string(), String::new());
    assert_eq!(action(&empty_lock, &replica()), REPLICATE_NONE, "the target never reports an empty lock");
    let mut locked = source();
    locked.user_defined.insert("X-Amz-Object-Lock-Mode".to_string(), "COMPLIANCE".to_string());
    assert_eq!(action(&locked, &replica()), REPLICATE_METADATA);
}

/// The same rule seen from the other side: a replica that answers a HEAD with an empty header value.
/// An empty lock header is as absent as the removed retention it echoes, an empty user metadata value
/// is an entry of its own.
#[test]
fn a_replica_that_reports_an_empty_header_is_only_equal_for_the_lock_keys() {
    let (mut source, mut replica) = (source(), replica());
    source.user_defined.insert("X-Amz-Object-Lock-Mode".to_string(), String::new());
    replica.metadata.insert("x-amz-object-lock-mode".to_string(), vec![String::new()]);
    replica.metadata.insert("X-Amz-Meta-Color".to_string(), vec![String::new()]);
    assert_eq!(action(&source, &replica), REPLICATE_METADATA, "the replica holds a user metadata entry the source does not, even with an empty value");

    let mut echo = replica.clone();
    echo.metadata.remove("X-Amz-Meta-Color");
    assert_eq!(action(&source, &echo), REPLICATE_NONE, "a replica that reports the removed retention back as an empty lock header is as in sync as one that says nothing");
}

#[test]
fn a_null_version_that_the_source_changed_after_the_target_is_left_alone_by_a_resync() {
    let newer = ObjectInfo { version_id: NULL_VERSION_ID.to_string(), mod_time: at(1_700_000_500), e_tag: "changed".to_string(), ..source() };
    let mut old_replica = replica();
    old_replica.version_id = NULL_VERSION_ID.to_string();
    let resync = ReplicaComparison::new(&newer, &old_replica, replication::EXISTING_OBJECT_REPLICATION_TYPE);
    assert!(resync.null_version_excluded_from_resync());
    assert_eq!(resync.action(), REPLICATE_NONE);
    let normal = ReplicaComparison::new(&newer, &old_replica, replication::OBJECT_REPLICATION_TYPE);
    assert!(!normal.null_version_excluded_from_resync());
    assert_eq!(normal.action(), REPLICATE_ALL);
}

struct Retention(std::result::Result<(Option<s3c::RetentionMode>, Option<Timestamp>), &'static str>);

#[async_trait::async_trait]
impl ObjectRetentionGetter for Retention {
    async fn get_object_retention(&self, _ctx: &Ctx, bucket_name: &str, object_name: &str, _version_id: &str) -> Result<(Option<s3c::RetentionMode>, Option<Timestamp>)> {
        match &self.0 {
            Ok(retention) => Ok(retention.clone()),
            Err(code) => Err(anyhow::Error::new(s3c::ErrorResponse { code: code.to_string(), bucket_name: bucket_name.to_string(), key: object_name.to_string(), ..Default::default() })),
        }
    }
}

fn removed_retention() -> ObjectInfo {
    let mut info = source();
    info.user_defined.insert("X-Amz-Object-Lock-Mode".to_string(), String::new());
    info
}

#[test]
fn a_retention_is_removed_at_the_source_when_the_lock_keys_are_empty_or_only_the_timestamp_is_left() {
    assert!(!retention_removed_at_source(&source()));
    assert!(retention_removed_at_source(&removed_retention()));
    let mut until = source();
    until.user_defined.insert("x-amz-object-lock-retain-until-date".to_string(), String::new());
    assert!(retention_removed_at_source(&until), "the spelling of the key does not matter");

    let timestamp_key = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}");
    let mut by_replication = source();
    by_replication.user_defined.insert(timestamp_key.clone(), "2024-01-01T00:00:00Z".to_string());
    assert!(retention_removed_at_source(&by_replication), "a timestamp without a mode");
    by_replication.user_defined.insert("X-Amz-Object-Lock-Mode".to_string(), "GOVERNANCE".to_string());
    assert!(!retention_removed_at_source(&by_replication), "a timestamp with a mode is a retention that was set");
}

#[tokio::test]
async fn the_target_confirms_a_removed_retention_only_when_it_says_it_has_none() {
    let ctx = Ctx::background();
    let none = Retention(Ok((None, None)));
    let empty = Retention(Ok((Some(s3c::RetentionMode(String::new())), None)));
    let held = Retention(Ok((Some(s3c::RetentionMode("COMPLIANCE".to_string())), None)));
    let no_lock = Retention(Err("NoSuchObjectLockConfiguration"));
    let denied = Retention(Err("AccessDenied"));
    assert!(target_retention_confirmed_absent(&ctx, &none, "bkt", "obj", "v1").await);
    assert!(target_retention_confirmed_absent(&ctx, &empty, "bkt", "obj", "v1").await);
    assert!(target_retention_confirmed_absent(&ctx, &no_lock, "bkt", "obj", "v1").await);
    assert!(!target_retention_confirmed_absent(&ctx, &held, "bkt", "obj", "v1").await);
    assert!(!target_retention_confirmed_absent(&ctx, &denied, "bkt", "obj", "v1").await);

    // the action for a target: what the comparison says, unless a removed retention is not confirmed
    let (removed, in_sync) = (removed_retention(), replica());
    let compare = |source: &'static ObjectInfo, replica: &'static s3c::ObjectInfo| ReplicaComparison::new(source, replica, replication::OBJECT_REPLICATION_TYPE);
    let (removed, in_sync): (&'static ObjectInfo, &'static s3c::ObjectInfo) = (Box::leak(Box::new(removed)), Box::leak(Box::new(in_sync)));
    assert_eq!(compare(removed, in_sync).action_for_target(&ctx, &none, "bkt", "obj").await, REPLICATE_NONE);
    assert_eq!(compare(removed, in_sync).action_for_target(&ctx, &held, "bkt", "obj").await, REPLICATE_METADATA);
    assert_eq!(compare(removed, in_sync).action_for_target(&ctx, &denied, "bkt", "obj").await, REPLICATE_METADATA);
    let plain: &'static ObjectInfo = Box::leak(Box::new(source()));
    assert_eq!(compare(plain, in_sync).action_for_target(&ctx, &held, "bkt", "obj").await, REPLICATE_NONE, "no retention was removed: the target is not asked");
    let mut changed = replica();
    changed.size = 9;
    let changed: &'static s3c::ObjectInfo = Box::leak(Box::new(changed));
    assert_eq!(compare(removed, changed).action_for_target(&ctx, &none, "bkt", "obj").await, REPLICATE_ALL);

    // a null version the resync leaves alone is not reopened by the confirmation
    let newer_null: &'static ObjectInfo = Box::leak(Box::new(ObjectInfo { version_id: NULL_VERSION_ID.to_string(), mod_time: at(1_700_000_500), ..removed_retention() }));
    let old_replica: &'static s3c::ObjectInfo = Box::leak(Box::new(s3c::ObjectInfo { version_id: NULL_VERSION_ID.to_string(), ..replica() }));
    let resync = ReplicaComparison::new(newer_null, old_replica, replication::EXISTING_OBJECT_REPLICATION_TYPE);
    assert_eq!(resync.action_for_target(&ctx, &held, "bkt", "obj").await, REPLICATE_NONE);
}
