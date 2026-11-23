//! The file of the resync status, which resyncs are resumed after a restart, and what the difference of a bucket reports
//! of a target.
use crate::BucketReplicationResyncStatus;
use crate::RESYNC_META_VERSION;
use crate::new_bucket_resync_status;
use crate::prelude::HashMap;
use super::*;
use crate::bucket_replication::resync_replication::read_resync_meta;
use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::admin_types;
use s3lite_types::reloc::usage_cache::ReplicationConfig;

fn file_of(format: u16, version: u16, body: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&format.to_le_bytes());
    data.extend_from_slice(&version.to_le_bytes());
    data.extend_from_slice(body);
    data
}

fn error_of(data: &[u8]) -> String {
    read_resync_meta(&mut BucketReplicationResyncStatus::default(), data).unwrap_err().to_string()
}

#[test]
fn a_resync_status_file_with_no_body_or_another_header_is_refused_with_the_reason() {
    assert_eq!(error_of(&[]), "replication resync: no data");
    assert_eq!(error_of(&[1, 0, 1, 0]), "replication resync: no data", "the header alone is no status");
    assert_eq!(error_of(&file_of(2, 1, b"x")), "resyncMeta: unknown format: 2");
    assert_eq!(error_of(&file_of(1, 9, b"x")), "resyncMeta: unknown version: 9");
    assert!(read_resync_meta(&mut BucketReplicationResyncStatus::default(), &file_of(1, 1, &[0xc1, 0xc1])).is_err(), "a body that is not a status");
}

#[test]
fn the_status_inside_a_resync_file_must_be_of_the_version_the_header_names() {
    let mut other = new_bucket_resync_status("bucket");
    other.version = 5;
    let body = other.marshal_msg(Vec::new()).unwrap();
    assert_eq!(error_of(&file_of(1, 1, &body)), "unexpected resync meta version: 5");

    let mut status = new_bucket_resync_status("bucket");
    status.id = 7;
    status.targets_map.insert("arn-1".to_string(), TargetReplicationResyncStatus { resync_id: "reset-1".to_string(), resync_status: RESYNC_STARTED, failed_count: 2, ..Default::default() });
    let body = status.marshal_msg(Vec::new()).unwrap();
    let mut read = BucketReplicationResyncStatus::default();
    read_resync_meta(&mut read, &file_of(1, 1, &body)).unwrap();
    assert_eq!((read.version, read.id), (RESYNC_META_VERSION, 7));
    let target = &read.targets_map["arn-1"];
    assert_eq!((target.resync_id.as_str(), target.resync_status, target.failed_count), ("reset-1", RESYNC_STARTED, 2));
}

#[test]
fn a_resync_that_failed_or_did_not_finish_is_resumed_and_one_that_ended_is_not() {
    let status_of = |status| TargetReplicationResyncStatus { resync_status: status, ..Default::default() };
    for resumed in [RESYNC_FAILED, RESYNC_STARTED, RESYNC_PENDING] {
        assert!(is_resumable(&status_of(resumed)), "{resumed:?}");
    }
    for settled in [RESYNC_COMPLETED, RESYNC_CANCELED] {
        assert!(!is_resumable(&status_of(settled)), "{settled:?}");
    }
    assert!(!is_resumable(&TargetReplicationResyncStatus::default()), "a target that never was resynced");
}

fn diff_over(options: admin_types::ReplDiffOpts) -> ReplicationDiff {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    ReplicationDiff { app, ctx: Ctx::background(), bucket: "bucket".to_string(), options, config: ReplicationConfig::default() }
}

fn replicated_object() -> ReplicateObjectInfo {
    let mut info = ReplicateObjectInfo::default();
    info.target_statuses.insert("arn-done".to_string(), replication::COMPLETED.clone());
    info.target_statuses.insert("arn-replica".to_string(), replication::REPLICA.clone());
    info.target_statuses.insert("arn-failed".to_string(), replication::FAILED.clone());
    info.target_purge_statuses.insert("arn-failed".to_string(), replication::VERSION_PURGE_PENDING.clone());
    info.target_purge_statuses.insert("arn-purged".to_string(), replication::VERSION_PURGE_COMPLETE.clone());
    info.target_purge_statuses.insert("arn-new".to_string(), replication::VERSION_PURGE_FAILED.clone());
    info
}

fn sorted(targets: HashMap<String, admin_types::TgtDiffInfo>) -> Vec<(String, String, String)> {
    let mut rows: Vec<_> = targets.into_iter().map(|(arn, info)| (arn, info.replication_status, info.delete_replication_status)).collect();
    rows.sort();
    rows
}

#[test]
fn the_difference_names_only_the_targets_that_are_not_done_unless_it_is_verbose() {
    let diff = diff_over(admin_types::ReplDiffOpts::default());
    let rows = sorted(diff.target_diffs(&replicated_object()));
    assert_eq!(rows, vec![
        ("arn-failed".to_string(), "FAILED".to_string(), "PENDING".to_string()),
        ("arn-new".to_string(), String::new(), "FAILED".to_string()),
    ]);

    let verbose = diff_over(admin_types::ReplDiffOpts { verbose: true, ..Default::default() });
    let rows = sorted(verbose.target_diffs(&replicated_object()));
    assert_eq!(rows, vec![
        ("arn-done".to_string(), "COMPLETED".to_string(), String::new()),
        ("arn-failed".to_string(), "FAILED".to_string(), "PENDING".to_string()),
        ("arn-new".to_string(), String::new(), "FAILED".to_string()),
        ("arn-purged".to_string(), String::new(), "COMPLETE".to_string()),
        ("arn-replica".to_string(), "REPLICA".to_string(), String::new()),
    ]);
}

#[test]
fn the_difference_can_be_asked_for_one_target() {
    let diff = diff_over(admin_types::ReplDiffOpts { arn: "arn-new".to_string(), verbose: true, ..Default::default() });
    assert!(diff.is_wanted("arn-new") && !diff.is_wanted("arn-failed"));
    assert!(diff_over(admin_types::ReplDiffOpts::default()).is_wanted("any"), "no ARN asked for means every target");
    let rows = sorted(diff.target_diffs(&replicated_object()));
    assert_eq!(rows, vec![("arn-new".to_string(), String::new(), "FAILED".to_string())]);
}

#[tokio::test]
async fn the_difference_stops_with_the_error_of_the_walk_and_drains_the_walk_of_a_canceled_request() {
    let failed = diff_over(admin_types::ReplDiffOpts::default());
    let (walk, walked) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(4);
    let (diffs, mut received) = tokio::sync::mpsc::channel(4);
    walk.send(ItemOrErr { item: ObjectInfo::default(), err: Some(anyhow!("the walk broke")) }).await.unwrap();
    walk.send(ItemOrErr { item: ObjectInfo::default(), err: None }).await.unwrap();
    failed.run(walked, diffs).await;
    let first = received.recv().await.expect("the error is reported");
    assert_eq!(first.err.map(|error| error.to_string()).as_deref(), Some("the walk broke"));
    assert!(received.recv().await.is_none(), "nothing after the error");

    let canceled = diff_over(admin_types::ReplDiffOpts::default());
    canceled.ctx.cancel();
    let (walk, walked) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(4);
    let (diffs, mut received) = tokio::sync::mpsc::channel(4);
    for name in ["a", "b", "c"] {
        walk.send(ItemOrErr { item: ObjectInfo { name: name.to_string(), ..Default::default() }, err: None }).await.unwrap();
    }
    drop(walk);
    canceled.run(walked, diffs).await;
    assert!(received.recv().await.is_none(), "a canceled request gets no difference, and the walk is consumed to its end");
}
