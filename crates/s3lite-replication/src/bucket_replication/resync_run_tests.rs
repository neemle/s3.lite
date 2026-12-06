//! The run of the resync of one target of a bucket: which listing it asks the object layer for, which
//! versions it hands to its workers, and what it leaves in the resync status of the bucket when it ends.
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::resyncer_status_tests::with_resync_metrics;
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::replication_pool::ReplicationPool;
use crate::bucket_replication::constants::{RESYNC_PARALLEL_ROUTINES, RESYNC_WORKER_INBOX};
use crate::bucket_replication::resync_run::ResyncRun;
use crate::bucket_replication::target_workflow_tests::{ARN, app_with_events, planned, Wire};
use crate::internal::bucket::replication;
use crate::*;
use http::Response;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

/// The bucket whose target is resynced.
const BUCKET: &str = "photos";
/// The reset the target of these tests is resynced under.
const RESET: &str = "reset-1";
/// A second destination of the same bucket, which no resync of these tests names.
const OTHER: &str = "arn:s3lite:replication::east:replica-bucket";
/// The two versions a listing hands out, in the order it yields them.
const FIRST: &str = "year/a.csv";
const SECOND: &str = "year/b.csv";
/// The instant the versions of these tests were written.
const BEFORE: i64 = 1_700_000_000;

/// The version id of a version of these tests: the target client accepts only a uuid (or "null") for a replicated version.
fn vid_of(name: &str) -> String {
    match name {
        FIRST => "11111111-1111-1111-1111-111111111111".into(),
        _ => "22222222-2222-2222-2222-222222222222".into(),
    }
}

/// The body of a version of these tests.
const BODY: &[u8] = b"hello";

/// The instant a version of these tests was written.
fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// The instant before which the resync of these tests copies the objects of a bucket.
fn after() -> Timestamp {
    Timestamp::from_unix(BEFORE + 86_400, 0).expect("a date inside the range of a timestamp")
}


/// The replication config of `BUCKET`: one enabled rule for each ARN given.
fn config_to(arns: &[&str]) -> replication::Config {
    let mut rules = Vec::new();
    for (index, arn) in arns.iter().enumerate() {
        rules.push(replication::Rule {
            id: format!("rule-{index}"),
            status: replication::ENABLED.into(),
            priority: (index + 1) as _,
            destination: replication::Destination { bucket: "replica-bucket".into(), arn: (*arn).into(), ..Default::default() },
            ..Default::default()
        });
    }
    replication::Config { rules, ..Default::default() }
}

/// The request to resync `ARN` of `BUCKET` under `RESET`, up to the instant its versions were written.
fn opts() -> ResyncOpts {
    ResyncOpts { bucket: BUCKET.into(), arn: ARN.into(), resync_id: RESET.into(), resync_before: stamp() }
}

/// The remote target of `BUCKET`: the replica of `ARN`, resyncing under `reset` everything written before `before`.
fn target(reset: &str, before: Timestamp) -> admin_types::BucketTarget {
    admin_types::BucketTarget { arn: ARN.into(), endpoint: "replica.example.test".into(), target_bucket: "replica-bucket".into(), reset_id: reset.into(), reset_before_date: before, ..Default::default() }
}

/// The version a listing hands out: written at the instant of these tests, with the per target status `internal` recorded for it.
fn version(name: &str, internal: &str) -> ObjectInfo {
    ObjectInfo {
        bucket: BUCKET.into(),
        name: name.into(),
        version_id: vid_of(name),
        size: BODY.len() as i64,
        mod_time: stamp(),
        replication_status_internal: internal.into(),
        ..Default::default()
    }
}

/// A node that resyncs the targets of `BUCKET`: the configuration of the bucket, its registered replica with a
/// planned wire, the object layer whose listing is walked, and the resync slot of the node.
struct Run {
    objects: Arc<SourceObjects>,
    resyncer: Arc<ReplicationResyncer>,
    registry: Arc<BucketTargetSys>,
    wire: Arc<Wire>,
}

/// The node of a bucket configured for `arns`, whose registered replica answers from `replies`; no target is
/// registered when `registered` is none. The replica of `ARN` resyncs under the reset its target carries.
fn node(configs: BucketConfigs, registered: Option<admin_types::BucketTarget>, replies: Vec<anyhow::Result<Response<ReqBody>>>) -> Run {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, configs);
    let objects = Arc::new(SourceObjects::default());
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    with_resync_metrics(app);
    let registry = with_replication_state(app);
    let (mut replica, wire) = planned(replies);
    replica.reset_id = RESET.into();
    registry.arn_remotes_map.lock().insert(ARN.to_string(), ArnTarget { client: Some(Arc::new(replica)), ..Default::default() });
    if let Some(target) = registered {
        registry.targets_map.lock().insert(BUCKET.to_string(), vec![target]);
    }
    let sizing = PoolSizing { workers: 0, failed_workers: 0, max_workers: 4, max_l_workers: 1, priority: "auto".into() };
    let stats_ctx = Ctx::background().child();
    stats_ctx.cancel();
    let stats = new_replication_stats(app, &stats_ctx, objects.clone() as Arc<dyn ObjectLayer>);
    app.repl.replication_stats.svc_set(Some(stats.clone() as Arc<dyn ReplicationStatsHandle>));
    let pool = Arc::new_cyclic(|me| ReplicationPool::new(Ctx::background(), objects.clone() as Arc<dyn ObjectLayer>, &sizing, stats, app, me.clone()));
    app.repl.replication_pool.set(Some(pool.clone() as Arc<dyn ReplicationPoolHandle>));
    Run { objects, resyncer: Arc::new(newresyncer(app)), registry, wire }
}

impl Run {
    /// Tracks `BUCKET` with the resync of `arn` under `RESET` at `status`, stopped at the version `object`.
    fn track(&self, arn: &str, status: ResyncStatusType, object: &str) {
        let state = TargetReplicationResyncStatus { resync_id: RESET.into(), resync_before_date: stamp(), resync_status: status, bucket: BUCKET.into(), object: object.into(), ..Default::default() };
        let mut bucket = new_bucket_resync_status(BUCKET);
        bucket.targets_map.insert(arn.into(), state);
        self.resyncer.status_map.lock().insert(BUCKET.into(), bucket);
    }

    /// The status this node keeps in memory for one target of `BUCKET`.
    fn state(&self, arn: &str) -> TargetReplicationResyncStatus {
        self.resyncer.status_map.lock().get(BUCKET).expect("the bucket is tracked").targets_map[arn].clone()
    }

    /// The listings this node asked the object layer for, as `bucket|prefix`.
    fn walks(&self) -> Vec<String> {
        self.objects.walks.lock().unwrap().clone()
    }

    /// Takes every resync slot of the node, so a run cannot find a free worker.
    async fn take_all_workers(&self) {
        for _ in 0..self.resyncer.worker_size {
            let _ = self.resyncer.worker_ch_rx.lock().await.recv().await;
        }
    }

    /// The resync of `ARN` of `BUCKET` on this node, as the resyncer of the node runs it.
    async fn run(&self, heal: bool, ctx: Ctx) {
        let cancel = ctx.clone();
        ResyncRun { resyncer: self.resyncer.clone(), ctx, object_api: self.objects.clone() as Arc<dyn ObjectLayer>, heal, options: opts() }.execute(&cancel).await;
    }
}

#[tokio::test]
async fn a_resync_of_a_bucket_whose_configuration_cannot_be_read_never_lists_it() {
    let run = node(BucketConfigs { replication: HashMap::from([(BUCKET.to_string(), config_to(&[ARN]))]), unreadable: vec![BUCKET.to_string()], ..Default::default() }, Some(target(RESET, after())), vec![]);
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert!(run.walks().is_empty(), "the resync stops before it asks for the listing of the bucket");
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED, "the run is reported as failed for the target");
}

/// A bucket that replicates nowhere at all: it has no replication configuration, so the resync of a
/// target of it stops where the configuration of the bucket is read, before any listing.
#[tokio::test]
async fn a_resync_of_a_bucket_without_a_replication_configuration_never_lists_it() {
    let run = node(BucketConfigs::default(), Some(target(RESET, after())), vec![]);
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert!(run.walks().is_empty(), "a bucket with no replication rule has no target to resync, so it is not listed");
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED, "the run is reported as failed for the target");
}

#[tokio::test]
async fn a_resync_of_a_bucket_with_no_registered_target_never_lists_it() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), None, vec![]);
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert!(run.walks().is_empty(), "there is no replica to resync, so the bucket is not listed");
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED);
}

#[tokio::test]
async fn a_resync_for_an_arn_the_configuration_of_the_bucket_does_not_name_stops() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[OTHER])), Some(target(RESET, after())), vec![]);
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert!(run.walks().is_empty(), "the bucket replicates to another destination than the ARN of the resync");
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED);
}

#[tokio::test]
async fn a_resync_whose_registered_target_has_no_client_stops_before_the_listing() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.registry.arn_remotes_map.lock().remove(ARN);
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert!(run.walks().is_empty(), "a replica this node has no client for is not resynced");
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED);
}

#[tokio::test]
async fn a_resync_whose_status_was_taken_away_does_not_list_the_bucket() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.track(ARN, RESYNC_PENDING, "");
    {
        let mut tracked = run.resyncer.status_map.lock();
        let bucket = tracked.get_mut(BUCKET).expect("the bucket is tracked");
        let mut state = bucket.targets_map.remove(ARN).expect("the target is tracked");
        state.resync_id = "another-reset".into();
        bucket.targets_map.insert("another-reset".into(), state);
    }

    run.run(false, Ctx::background()).await;

    assert!(run.walks().is_empty(), "the resync this run belongs to is no longer tracked");
    assert_eq!(run.state("another-reset").resync_status, RESYNC_PENDING, "the resync that is tracked is left alone");
}

#[tokio::test]
async fn a_heal_run_lists_the_bucket_without_marking_a_resync_started() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target("", Timestamp::default())), vec![]);
    run.objects.walk_over(BUCKET, vec![version(FIRST, "")]);

    run.run(true, Ctx::background()).await;

    assert_eq!(run.walks(), vec![format!("{BUCKET}|")], "a heal lists the whole bucket with no prefix");
    assert!(run.wire.take_requests().is_empty(), "a version no target asks for is never sent to the replica");
}

/// The run of a heal resumes where the run it replaces stopped: the versions the listing hands out
/// before the version that run stopped at are not attempted again, only that version is.
#[tokio::test]
async fn a_heal_run_resumes_at_the_version_its_previous_run_stopped_at() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.objects.walk_over(BUCKET, vec![version(FIRST, ""), version(SECOND, "")]);
    run.track(ARN, RESYNC_FAILED, SECOND);

    run.run(true, Ctx::background()).await;

    assert_eq!(run.walks(), vec![format!("{BUCKET}|")], "a heal lists the whole bucket");
    assert_eq!(run.state(ARN).object, SECOND, "the version the previous run stopped at is the one that is attempted again");
    assert_eq!((run.state(ARN).failed_count, run.state(ARN).replicated_count), (1, 0), "the version before the checkpoint of the run is never attempted, counted or copied");
    assert!(run.wire.take_requests().is_empty(), "a version this node cannot read is never sent to the replica");
    assert_eq!(run.state(ARN).resync_status, RESYNC_COMPLETED, "the listing was gone through to the end");
}

#[tokio::test]
async fn a_listing_that_cannot_read_the_bucket_ends_the_resync_as_failed() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.objects.walk_failing.lock().unwrap().insert(BUCKET.to_string());
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert_eq!(run.walks(), vec![format!("{BUCKET}|")]);
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED, "the run that could not list the bucket did not finish");
}

#[tokio::test]
async fn a_listing_that_stops_half_way_ends_the_resync_as_failed() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target("", Timestamp::default())), vec![]);
    run.objects.walk_over(BUCKET, vec![version(FIRST, "")]);
    run.objects.walk_errors.lock().unwrap().insert(BUCKET.to_string());
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED, "the versions after the refusal were never listed");
    assert_eq!(run.state(ARN).replicated_count, 0);
}

#[tokio::test]
async fn a_resync_of_versions_its_replica_already_holds_completes_without_sending_anything() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target("", Timestamp::default())), vec![]);
    run.objects.walk_over(BUCKET, vec![version(FIRST, &format!("{ARN}=COMPLETED;")), version(SECOND, &format!("{ARN}=COMPLETED;"))]);
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert!(run.wire.take_requests().is_empty(), "the replica already holds both versions, so the resync has nothing to send it");
    assert_eq!(run.state(ARN).resync_status, RESYNC_COMPLETED, "the listing was gone through to the end");
    assert_eq!((run.state(ARN).replicated_count, run.state(ARN).failed_count), (0, 0), "nothing was copied and nothing failed");
}
#[tokio::test]
async fn a_resync_canceled_while_the_bucket_is_still_listing_stops_the_walk() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.objects.walk_stalls.lock().unwrap().insert(BUCKET.to_string());
    run.track(ARN, RESYNC_PENDING, "");

    run.run(false, Ctx::background()).await;

    assert_eq!(run.walks(), vec![format!("{BUCKET}|")]);
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED, "a run canceled half-way through the listing did not complete");
}

#[tokio::test]
async fn a_resync_canceled_before_a_worker_is_free_is_recorded_as_canceled() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.take_all_workers().await;
    run.track(ARN, RESYNC_PENDING, "");
    let ctx = Ctx::background();
    ctx.cancel_with_cause(Some(anyhow::Error::new(ErrResyncCanceled)));

    run.run(false, ctx).await;

    assert!(run.walks().is_empty(), "the run never took a worker, so it never listed the bucket");
    assert_eq!(run.state(ARN).resync_status, RESYNC_CANCELED, "a canceled resync is never persisted as a failure");
}

#[tokio::test]
async fn a_run_stopped_for_another_reason_keeps_its_failure() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    run.take_all_workers().await;
    run.track(ARN, RESYNC_PENDING, "");
    let ctx = Ctx::background();
    ctx.cancel();

    run.run(false, ctx).await;

    assert!(run.walks().is_empty());
    assert_eq!(run.state(ARN).resync_status, RESYNC_PENDING, "only the cause of a resync cancellation marks the target canceled; any other stop leaves the status of the run alone");
}

/// The run that the start of a resync spawns for itself: it lists the bucket on its own and ends the
/// resync it was started for, leaving no cancel handle behind.
#[tokio::test]
async fn the_run_a_started_resync_spawns_lists_the_bucket_and_ends_its_own_resync() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);

    run.resyncer.clone().start(&Ctx::background(), run.objects.clone() as Arc<dyn ObjectLayer>, opts()).await.expect("the resync of a bucket that holds nothing yet still starts");

    let mut rounds = 0;
    while rounds < 500 && run.state(ARN).resync_status != RESYNC_COMPLETED {
        rounds += 1;
        tokio::task::yield_now().await;
    }
    assert_eq!(run.state(ARN).resync_status, RESYNC_COMPLETED, "the run a started resync spawns walks the bucket and marks its target done");
    assert!(run.resyncer.cancel_resyncs.lock().is_empty(), "the run of a resync that ended leaves no cancel handle for the bucket");
    assert_eq!(run.walks(), vec![format!("{BUCKET}|")], "the run lists the whole bucket once");
    assert!(run.wire.take_requests().is_empty(), "a bucket with no version copies nothing to the replica");
}

/// The worker of a resync that a version of `BUCKET` is handed to: the run routes a version by the hash of
/// its bucket and name, so a test that wants one worker chooses the names that land on it.
fn worker_of(name: &str) -> usize {
    (xxhash_rust::xxh3::xxh3_64(format!("{BUCKET}{name}").as_bytes()) % RESYNC_PARALLEL_ROUTINES as u64) as usize
}

/// `count` versions of `BUCKET` that all go to the worker the first of them lands on, in listing order.
fn one_worker_versions(count: usize) -> Vec<ObjectInfo> {
    let chosen = worker_of("bulk/0000");
    let mut versions = Vec::with_capacity(count);
    let mut index = 0usize;
    while versions.len() < count {
        let name = format!("bulk/{index:04}");
        index += 1;
        if worker_of(&name) == chosen {
            versions.push(version(&name, ""));
        }
    }
    versions
}

/// A resync whose worker no longer takes versions: the run is waiting for a place in an inbox that is full,
/// and a cancel of the run ends it there instead of handing on the versions that are still waiting.
#[tokio::test]
async fn a_resync_canceled_while_its_worker_is_full_stops_without_reading_the_waiting_versions() {
    let run = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())), vec![]);
    // More versions than one worker can hold, all routed to the same worker, and the first of them is a
    // read that never ends, so the worker stops taking anything else.
    let versions = one_worker_versions(RESYNC_WORKER_INBOX + RESYNC_PARALLEL_ROUTINES);
    let held = versions[0].name.clone();
    run.objects.walk_over(BUCKET, versions);
    run.objects.stalled_reads.lock().unwrap().insert(held.clone());
    // The listing has handed out more versions than the worker can hold and more than the run can hold
    // for it, so the run is parked on the send of one more version.
    let listing_caught_up = run.objects.walk_gate(RESYNC_WORKER_INBOX + 3);
    run.track(ARN, RESYNC_PENDING, "");

    let ctx = Ctx::background();
    let cancel = ctx.clone();
    tokio::join!(run.run(false, ctx), async move {
        listing_caught_up.await.expect("the listing handed out every version it was asked for");
        cancel.cancel();
    });

    assert_eq!(run.walks(), vec![format!("{BUCKET}|")]);
    assert_eq!(run.state(ARN).resync_status, RESYNC_FAILED, "the run that was waiting for a place in a full inbox did not finish");
    assert_eq!(run.objects.reads.lock().unwrap().len(), 1, "only the version the worker took is read; the versions waiting in its inbox never are");
    assert!(run.wire.take_requests().is_empty(), "nothing of a resync that stopped with a full worker inbox reaches the replica");
}
