//! The metadata-only copy: which stamps a replica is given, and what makes the copy impossible before it starts.
use super::*;
use crate::bucket_replication::target_workflow_tests::{planned, OBJECT, VERSION, Wire};
use crate::internal::bucket::replication;
use crate::ObjectInfo;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::replication::TAGGING_TIMESTAMP;
use std::collections::HashMap;

const SOURCE_BUCKET: &str = "source-bucket";
const MOD_TIME: i64 = 1_700_000_000;

/// A fixture owning everything the copy borrows, with a wire that was never asked for anything.
struct Fixture {
    ctx: Ctx,
    info: ReplicateObjectInfo,
    target: TargetClient,
    wire: std::sync::Arc<Wire>,
    source: ObjectInfo,
}

impl Fixture {
    fn with(source: ObjectInfo) -> Self {
        let (target, wire) = planned(vec![]);
        Self {
            ctx: Ctx::background(),
            info: ReplicateObjectInfo {
                bucket: SOURCE_BUCKET.into(),
                name: OBJECT.into(),
                version_id: VERSION.into(),
                op_type: replication::METADATA_REPLICATION_TYPE,
                ..Default::default()
            },
            target,
            wire,
            source,
        }
    }

    fn copy(&self) -> MetadataCopy<'_> {
        MetadataCopy::new(&self.ctx, &self.info, &self.target, &self.source)
    }
}

fn version(headers: &[(&str, &str)], user_tags: &str) -> ObjectInfo {
    ObjectInfo {
        bucket: SOURCE_BUCKET.into(),
        name: OBJECT.into(),
        version_id: VERSION.into(),
        mod_time: Timestamp::from_secs_nanos(MOD_TIME, 0),
        content_type: "text/csv".into(),
        user_defined: headers.iter().map(|(name, value)| ((*name).to_string(), (*value).to_string())).collect::<HashMap<String, String>>(),
        user_tags: user_tags.into(),
        ..Default::default()
    }
}

fn reserved(name: &str) -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}{name}")
}

#[test]
fn a_plain_version_copies_its_content_type_and_tags_and_carries_no_lock_stamp() {
    let fixture = Fixture::with(version(&[], "team=ops"));
    let options = fixture.copy().options().unwrap();

    assert_eq!(options.metadata.get(xhttp::CONTENT_TYPE).map(String::as_str), Some("text/csv"));
    assert_eq!(options.metadata.get(xhttp::AMZ_OBJECT_TAGGING).map(String::as_str), Some("team=ops"), "the tags are replaced, not merged");
    assert_eq!(options.metadata.get(xhttp::AMZ_TAG_DIRECTIVE).map(String::as_str), Some("REPLACE"));
    assert_eq!(options.source.version_id, VERSION, "the copy reads the version of the source");
    assert_eq!(options.destination.internal.source_version_id, VERSION);
    assert!(options.destination.internal.replication_request, "a replica write is always marked as replication");
    assert_eq!(options.destination.internal.tagging_timestamp, Timestamp::from_secs_nanos(MOD_TIME, 0), "the tags of a version are stamped with its own modification time");
    assert_eq!(options.destination.internal.legalhold_timestamp, Timestamp::default(), "nothing was ever put on legal hold");
    assert_eq!(options.destination.internal.retention_timestamp, Timestamp::default());
}

#[test]
fn a_hold_or_a_retain_until_date_at_the_source_is_stamped_with_the_time_of_the_version() {
    let fixture = Fixture::with(version(&[(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON"), (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2030-01-01T00:00:00Z")], ""));
    let options = fixture.copy().options().unwrap();

    let mod_time = Timestamp::from_secs_nanos(MOD_TIME, 0);
    assert_eq!(options.destination.internal.legalhold_timestamp, mod_time, "the hold was applied no later than the version was written");
    assert_eq!(options.destination.internal.retention_timestamp, mod_time);
    assert_eq!(options.destination.internal.tagging_timestamp, Timestamp::default(), "an untagged version has no tag revision to carry");
}

#[test]
fn the_stamp_written_on_disk_at_the_source_wins_over_the_modification_time() {
    let fixture = Fixture::with(version(&[
        (&reserved(OBJECT_LOCK_RETENTION_TIMESTAMP), "2024-03-01T00:00:00Z"),
        (&reserved(OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP), "2024-04-01T00:00:00Z"),
    ], ""));
    let options = fixture.copy().options().unwrap();

    assert_eq!(options.destination.internal.retention_timestamp, parse_rfc3339_nano("2024-03-01T00:00:00Z").unwrap(), "the date the retention really took effect");
    assert_eq!(options.destination.internal.legalhold_timestamp, parse_rfc3339_nano("2024-04-01T00:00:00Z").unwrap());
}

#[test]
fn a_retention_stamp_that_is_not_a_date_leaves_the_copy_at_the_time_of_the_version() {
    let fixture = Fixture::with(version(&[(&reserved(OBJECT_LOCK_RETENTION_TIMESTAMP), "tomorrow"), (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2030-01-01T00:00:00Z")], ""));
    let options = fixture.copy().options().unwrap();

    assert_eq!(options.destination.internal.retention_timestamp, Timestamp::from_secs_nanos(MOD_TIME, 0), "the unreadable stamp is ignored, the header stamp stays");
}

#[tokio::test]
async fn an_unreadable_tag_stamp_refuses_the_copy_before_a_single_request_leaves() {
    let fixture = Fixture::with(version(&[(&reserved(TAGGING_TIMESTAMP), "not-a-date")], "team=ops"));
    let error = fixture.copy().options().err().expect("the tag revision of the source cannot be read");
    let failure = fixture.copy().run().await.err().expect("the copy is refused");
    assert_eq!(failure.to_string(), error.to_string(), "the refusal says exactly why the options could not be built");
    assert!(fixture.wire.take_requests().is_empty(), "nothing was asked of the target");
}

#[test]
fn a_hold_stamp_that_is_not_a_date_leaves_the_hold_at_the_time_of_the_version() {
    let fixture = Fixture::with(version(&[(&reserved(OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP), "yesterday"), (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")], ""));
    let options = fixture.copy().options().unwrap();

    assert_eq!(options.destination.internal.legalhold_timestamp, Timestamp::from_secs_nanos(MOD_TIME, 0), "a hold stamp this node cannot read does not erase the modification time it already fell back to");
    assert_eq!(options.destination.internal.retention_timestamp, Timestamp::default(), "the unreadable stamp says nothing about a retention");
}
