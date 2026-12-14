use super::*;

/// The bucket whose target is resynced.
pub(super) const BUCKET: &str = "photos";
/// The reset the target of these tests is resynced under.
pub(super) const RESET: &str = "reset-1";
/// A second destination of the same bucket, which no resync of these tests names.
const OTHER: &str = "arn:s3lite:replication::east:replica-bucket";
/// The two versions a listing hands out, in the order it yields them.
pub(super) const FIRST: &str = "year/a.csv";
pub(super) const SECOND: &str = "year/b.csv";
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
pub(super) fn after() -> Timestamp {
    Timestamp::from_unix(BEFORE + 86_400, 0).expect("a date inside the range of a timestamp")
}


/// The replication config of `BUCKET`: one enabled rule for each ARN given.
pub(super) fn config_to(arns: &[&str]) -> replication::Config {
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
pub(super) fn opts() -> ResyncOpts {
    ResyncOpts { bucket: BUCKET.into(), arn: ARN.into(), resync_id: RESET.into(), resync_before: stamp() }
}

/// The remote target of `BUCKET`: the replica of `ARN`, resyncing under `reset` everything written before `before`.
pub(super) fn target(reset: &str, before: Timestamp) -> admin_types::BucketTarget {
    admin_types::BucketTarget { arn: ARN.into(), endpoint: "replica.example.test".into(), target_bucket: "replica-bucket".into(), reset_id: reset.into(), reset_before_date: before, ..Default::default() }
}

/// The version a listing hands out: written at the instant of these tests, with the per target status `internal` recorded for it.
pub(super) fn version(name: &str, internal: &str) -> ObjectInfo {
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
pub(super) struct Run {
    pub(super) objects: Arc<SourceObjects>,
    pub(super) resyncer: Arc<ReplicationResyncer>,
    pub(super) registry: Arc<BucketTargetSys>,
    pub(super) wire: Arc<Wire>,
}

/// The node of a bucket configured for `arns`, whose registered replica answers from `replies`; no target is
/// registered when `registered` is none. The replica of `ARN` resyncs under the reset its target carries.
pub(super) fn node(configs: BucketConfigs, registered: Option<admin_types::BucketTarget>, replies: Vec<anyhow::Result<Response<ReqBody>>>) -> Run {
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
    pub(super) fn track(&self, arn: &str, status: ResyncStatusType, object: &str) {
        let state = TargetReplicationResyncStatus { resync_id: RESET.into(), resync_before_date: stamp(), resync_status: status, bucket: BUCKET.into(), object: object.into(), ..Default::default() };
        let mut bucket = new_bucket_resync_status(BUCKET);
        bucket.targets_map.insert(arn.into(), state);
        self.resyncer.status_map.lock().insert(BUCKET.into(), bucket);
    }

    /// The status this node keeps in memory for one target of `BUCKET`.
    pub(super) fn state(&self, arn: &str) -> TargetReplicationResyncStatus {
        self.resyncer.status_map.lock().get(BUCKET).expect("the bucket is tracked").targets_map[arn].clone()
    }

    /// The listings this node asked the object layer for, as `bucket|prefix`.
    pub(super) fn walks(&self) -> Vec<String> {
        self.objects.walks.lock().unwrap().clone()
    }

    /// Takes every resync slot of the node, so a run cannot find a free worker.
    pub(super) async fn take_all_workers(&self) {
        for _ in 0..self.resyncer.worker_size {
            let _ = self.resyncer.worker_ch_rx.lock().await.recv().await;
        }
    }

    /// The resync of `ARN` of `BUCKET` on this node, as the resyncer of the node runs it.
    pub(super) async fn run(&self, heal: bool, ctx: Ctx) {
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
