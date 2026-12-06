//! The difference of a bucket: which of its versions a node reports as not replicated, which ones it leaves out,
//! and what makes the request itself fail.
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::resync_replication::get_replication_diff;
use crate::bucket_replication::target_workflow_tests::{ARN, app_with_events};
use crate::internal::bucket::replication;
use crate::*;
use anyhow::Result;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

/// The bucket whose difference is asked for.
const BUCKET: &str = "photos";
/// The reset the registered replica of the bucket is resynced under.
const RESET: &str = "reset-1";
/// A second destination, which the configuration of the bucket does not name.
const OTHER: &str = "arn:s3lite:replication::east:replica-bucket";
/// The instant the versions of these tests were written.
const BEFORE: i64 = 1_700_000_000;

/// The instant a version of these tests was written.
fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// The instant before which the resync of the registered replica copies the objects of the bucket.
fn after() -> Timestamp {
    Timestamp::from_unix(BEFORE + 86_400, 0).expect("a date inside the range of a timestamp")
}

/// One enabled replication rule for each ARN given, restricted to `prefix`.
fn rules(arns: &[&str], prefix: &str) -> Vec<replication::Rule> {
    arns.iter().enumerate().map(|(index, arn)| replication::Rule {
        id: format!("rule-{index}"),
        status: replication::ENABLED.into(),
        priority: (index + 1) as _,
        destination: replication::Destination { bucket: "replica-bucket".into(), arn: (*arn).into(), ..Default::default() },
        filter: replication::Filter { prefix: prefix.to_string(), ..Default::default() },
        ..Default::default()
    }).collect()
}

/// The registered replica of `ARN`, resyncing everything written before `before`.
fn target(before: Timestamp) -> admin_types::BucketTarget {
    admin_types::BucketTarget { arn: ARN.into(), endpoint: "replica.example.test".into(), target_bucket: "replica-bucket".into(), reset_id: RESET.into(), reset_before_date: before, ..Default::default() }
}

/// A version of the bucket of these tests: written at `stamp`, holding the aggregate replication status
/// `aggregate` and the per target statuses `internal` (each of them `arn=STATUS;`).
fn version(name: &str, aggregate: &str, internal: &str) -> ObjectInfo {
    ObjectInfo {
        bucket: BUCKET.into(),
        name: name.into(),
        version_id: "11111111-1111-1111-1111-111111111111".into(),
        size: 5,
        mod_time: stamp(),
        replication_status: replication::StatusType(aggregate.to_string()),
        replication_status_internal: internal.to_string(),
        ..Default::default()
    }
}

/// The versioning of the bucket of these tests: every prefix is versioned except the ones a test names,
/// which the bucket versioning extension keeps out of versioning.
#[derive(Default)]
pub(super) struct Prefixes {
    pub(super) suspended: Vec<String>,
}

s3lite_service_core::impl_hub_any!(Prefixes);

impl Prefixes {
    fn excluded(&self, object: &str) -> bool {
        self.suspended.iter().any(|prefix| object.starts_with(prefix.as_str()))
    }
}

#[async_trait]
impl BucketVersioningQueries for Prefixes {
    async fn enabled(&self, _: &str) -> bool {
        true
    }

    async fn prefix_enabled(&self, _: &str, object: &str) -> bool {
        !self.excluded(object)
    }

    async fn suspended(&self, _: &str) -> bool {
        false
    }

    async fn prefix_suspended(&self, _: &str, object: &str) -> bool {
        self.excluded(object)
    }

    async fn get_value(&self, _: &str) -> Result<s3lite_service_core::internal::bucket::versioning::Versioning> {
        unreachable!("the difference of a bucket does not read the versioning value of the bucket")
    }
}

/// A node holding the bucket of these tests: its replication configuration, its registered replica, and the
/// object layer whose listing of the bucket hands out `versions`.
struct Node {
    app: &'static AppState,
    objects: Arc<SourceObjects>,
}

fn node(configs: BucketConfigs, remote: Option<admin_types::BucketTarget>, versions: Vec<ObjectInfo>) -> Node {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, configs);
    let objects = Arc::new(SourceObjects::default());
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let registry = with_replication_state(app);
    if let Some(target) = remote {
        registry.targets_map.lock().insert(BUCKET.to_string(), vec![target]);
    }
    objects.walk_over(BUCKET, versions);
    Node { app, objects }
}

/// A node configured with `arns` (restricted to `prefix`) and the registered replica of `ARN`.
fn replicated(arns: &[&str], prefix: &str, versions: Vec<ObjectInfo>) -> Node {
    node(BucketConfigs::with_replication(BUCKET, replication::Config { rules: rules(arns, prefix), ..Default::default() }), Some(target(after())), versions)
}

impl Node {
    /// The difference of the bucket, as the rows the node reports for it, ordered by object name.
    async fn diff(&self, options: admin_types::ReplDiffOpts) -> Vec<admin_types::DiffInfo> {
        let ctx = Ctx::background();
        self.diff_under(&ctx, options).await
    }

    async fn diff_under(&self, ctx: &Ctx, options: admin_types::ReplDiffOpts) -> Vec<admin_types::DiffInfo> {
        let mut received = get_replication_diff(self.app, ctx, self.objects.clone() as Arc<dyn ObjectLayer>, BUCKET, options).await.expect("the bucket of these tests is replicated to a registered replica");
        let mut rows: Vec<admin_types::DiffInfo> = Vec::new();
        while let Some(row) = received.recv().await {
            rows.push(row);
        }
        rows.sort_by(|left, right| left.object.cmp(&right.object));
        rows
    }
}

/// A reported row as the facts a caller reads out of it: the version, its aggregate statuses and the status of
/// each of its targets.
fn row_of(diff: &admin_types::DiffInfo) -> (String, String, String, Vec<(String, String, String)>) {
    let mut targets: Vec<(String, String, String)> = diff.targets.iter().map(|(arn, status)| (arn.clone(), status.replication_status.clone(), status.delete_replication_status.clone())).collect();
    targets.sort();
    (diff.object.clone(), diff.replication_status.clone(), diff.delete_replication_status.clone(), targets)
}

fn rows(diffs: Vec<admin_types::DiffInfo>) -> Vec<(String, String, String, Vec<(String, String, String)>)> {
    diffs.iter().map(row_of).collect()
}

#[tokio::test]
async fn the_difference_of_a_bucket_reports_only_the_versions_its_replica_does_not_hold() {
    let node = replicated(&[ARN], "", vec![
        version("year/new.csv", "", ""),
        version("year/failed.csv", "FAILED", &format!("{ARN}=FAILED;")),
        version("year/done.csv", "COMPLETED", &format!("{ARN}=COMPLETED;")),
        version("year/replica.csv", "REPLICA", &format!("{ARN}=REPLICA;")),
    ]);

    assert_eq!(rows(node.diff(admin_types::ReplDiffOpts::default()).await), vec![
        ("year/failed.csv".to_string(), "FAILED".to_string(), String::new(), vec![(ARN.to_string(), "FAILED".to_string(), String::new())]),
        ("year/new.csv".to_string(), String::new(), String::new(), Vec::new()),
    ], "a version the replica never took is a difference; one that completed or came from the replica is not");
}

#[tokio::test]
async fn the_verbose_difference_of_a_bucket_names_the_versions_that_are_already_replicated() {
    let node = replicated(&[ARN], "", vec![
        version("year/new.csv", "", ""),
        version("year/done.csv", "COMPLETED", &format!("{ARN}=COMPLETED;")),
        version("year/replica.csv", "REPLICA", &format!("{ARN}=REPLICA;")),
    ]);

    assert_eq!(rows(node.diff(admin_types::ReplDiffOpts { verbose: true, ..Default::default() }).await), vec![
        ("year/done.csv".to_string(), "COMPLETED".to_string(), String::new(), vec![(ARN.to_string(), "COMPLETED".to_string(), String::new())]),
        ("year/new.csv".to_string(), String::new(), String::new(), Vec::new()),
        ("year/replica.csv".to_string(), "REPLICA".to_string(), String::new(), vec![(ARN.to_string(), "REPLICA".to_string(), String::new())]),
    ], "asked verbosely the node reports every version of the bucket with the status of every one of its targets");
}

#[tokio::test]
async fn a_version_outside_the_prefix_of_the_replication_rule_is_not_a_difference_of_the_bucket() {
    let node = replicated(&[ARN], "docs/", vec![version("docs/report.csv", "", ""), version("year/report.csv", "", "")]);

    assert_eq!(rows(node.diff(admin_types::ReplDiffOpts::default()).await), vec![
        ("docs/report.csv".to_string(), String::new(), String::new(), Vec::new()),
    ], "a pre-existing version no rule of the bucket takes is not something the replica is missing");
}

#[tokio::test]
async fn a_version_of_a_prefix_the_bucket_keeps_out_of_versioning_is_never_a_difference() {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, BucketConfigs::with_replication(BUCKET, replication::Config { rules: rules(&[ARN], ""), ..Default::default() }));
    let objects = Arc::new(SourceObjects::default());
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    let registry = with_replication_state(app);
    registry.targets_map.lock().insert(BUCKET.to_string(), vec![target(after())]);
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Prefixes { suspended: vec!["legacy/".to_string()] }) as Arc<dyn BucketVersioningHandle>));
    objects.walk_over(BUCKET, vec![version("legacy/old.csv", "", ""), version("year/report.csv", "", "")]);

    let mut received = get_replication_diff(app, &Ctx::background(), objects as Arc<dyn ObjectLayer>, BUCKET, admin_types::ReplDiffOpts::default()).await.expect("the bucket of these tests is replicated to a registered replica");
    let mut reported: Vec<String> = Vec::new();
    while let Some(row) = received.recv().await {
        reported.push(row.object);
    }
    reported.sort();
    assert_eq!(reported, vec!["year/report.csv".to_string()], "a version of a prefix the bucket keeps out of versioning is never replicated, so its absence at the replica is not a difference");
}

#[tokio::test]
async fn the_difference_of_a_bucket_can_be_asked_for_one_prefix() {
    let node = replicated(&[ARN], "", vec![version("year/a.csv", "", ""), version("docs/b.csv", "", "")]);

    let under = node.diff(admin_types::ReplDiffOpts { prefix: "year/".to_string(), ..Default::default() }).await;
    assert_eq!(under.iter().map(|row| row.object.clone()).collect::<Vec<_>>(), vec!["year/a.csv".to_string()], "only the versions under the asked prefix are looked at");
    assert_eq!(node.objects.walks.lock().unwrap().clone(), vec![format!("{BUCKET}|year/")], "the object layer is asked for the listing under the prefix");
}

#[tokio::test]
async fn the_difference_asked_for_another_target_names_no_target_of_its_bucket() {
    let node = replicated(&[ARN], "", vec![version("year/failed.csv", "FAILED", &format!("{ARN}=FAILED;"))]);

    let asked = node.diff(admin_types::ReplDiffOpts { arn: OTHER.to_string(), ..Default::default() }).await;
    assert_eq!(rows(asked), vec![("year/failed.csv".to_string(), "FAILED".to_string(), String::new(), Vec::new())], "the version is still reported, with no status of a target the caller did not ask about");

    let mine = node.diff(admin_types::ReplDiffOpts { arn: ARN.to_string(), ..Default::default() }).await;
    assert_eq!(rows(mine), vec![("year/failed.csv".to_string(), "FAILED".to_string(), String::new(), vec![(ARN.to_string(), "FAILED".to_string(), String::new())])], "asked for the target of the bucket, the same row names it");
}

#[tokio::test]
async fn the_difference_of_a_bucket_without_a_replication_configuration_holds_no_missing_version() {
    let node = node(BucketConfigs::default(), Some(target(after())), vec![version("year/report.csv", "", ""), version("year/done.csv", "COMPLETED", &format!("{ARN}=COMPLETED;"))]);
    assert!(node.diff(admin_types::ReplDiffOpts::default()).await.is_empty(), "a bucket that replicates nowhere has no version its replica is missing, even for a version that was once replicated");
    assert_eq!(node.objects.walks.lock().unwrap().clone(), vec![format!("{BUCKET}|")], "the node still lists the bucket it was asked about");
}

#[tokio::test]
async fn the_difference_of_a_bucket_whose_configuration_cannot_be_read_is_refused() {
    let mut configs = BucketConfigs::with_replication(BUCKET, replication::Config { rules: rules(&[ARN], ""), ..Default::default() });
    configs.unreadable.push(BUCKET.to_string());
    let node = node(configs, Some(target(after())), vec![version("year/report.csv", "", "")]);
    assert!(get_replication_diff(node.app, &Ctx::background(), node.objects.clone() as Arc<dyn ObjectLayer>, BUCKET, admin_types::ReplDiffOpts::default()).await.is_err(), "a configuration the node cannot read is not an absence of replication");
    assert!(node.objects.walks.lock().unwrap().is_empty(), "its listing is never taken");
}

#[tokio::test]
async fn the_difference_of_a_bucket_with_no_registered_replica_is_refused() {
    let node = node(BucketConfigs::with_replication(BUCKET, replication::Config { rules: rules(&[ARN], ""), ..Default::default() }), None, vec![version("year/report.csv", "", "")]);
    assert!(get_replication_diff(node.app, &Ctx::background(), node.objects.clone() as Arc<dyn ObjectLayer>, BUCKET, admin_types::ReplDiffOpts::default()).await.is_err(), "the node does not know the replica the configuration of the bucket names");
    assert!(node.objects.walks.lock().unwrap().is_empty(), "its listing is never taken");
}

#[tokio::test]
async fn the_difference_of_a_bucket_whose_listing_cannot_be_read_is_refused() {
    let node = replicated(&[ARN], "", Vec::new());
    node.objects.walk_failing.lock().unwrap().insert(BUCKET.to_string());
    assert!(get_replication_diff(node.app, &Ctx::background(), node.objects.clone() as Arc<dyn ObjectLayer>, BUCKET, admin_types::ReplDiffOpts::default()).await.is_err(), "a bucket that cannot be listed has no difference");
}

#[tokio::test]
async fn a_canceled_difference_request_reports_nothing() {
    let node = replicated(&[ARN], "", vec![version("year/new.csv", "", ""), version("year/failed.csv", "FAILED", &format!("{ARN}=FAILED;"))]);
    let ctx = Ctx::background();
    ctx.cancel();
    assert!(node.diff_under(&ctx, admin_types::ReplDiffOpts::default()).await.is_empty(), "a difference no one is waiting for anymore reports nothing, even though the listing of the bucket was taken");
}
