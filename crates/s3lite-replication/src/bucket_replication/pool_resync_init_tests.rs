//! The resync a node loads when it comes up: which buckets it tracks, which resync of a bucket it
//! resumes from its drive, and what it leaves alone when the status of a bucket cannot be read.
use crate::admin_types;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::{SourceObjects, with_replication_state};
use crate::bucket_replication::pool_sizing::PoolSizing;
use crate::bucket_replication::replication_pool::ReplicationPool;
use crate::bucket_replication::resyncer_status_tests::with_resync_metrics;
use crate::bucket_replication::target_workflow_tests::{ARN, app_with_events, planned};
use crate::domain::kernel::pathx;
use crate::internal::bucket::replication;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::Arc;

/// The bucket whose resync the node loads.
const BUCKET: &str = "photos";
/// A second bucket the node is asked to load, which never had a resync.
const OTHER: &str = "movies";
/// The reset the resync of `BUCKET` runs under.
const RESET: &str = "reset-1";
/// The instant the versions of these tests were written.
const BEFORE: i64 = 1_700_000_000;

/// The instant a resync of these tests resynced up to.
fn stamp() -> Timestamp {
    Timestamp::from_unix(BEFORE, 0).expect("a date inside the range of a timestamp")
}

/// The instant after which a resync of these tests leaves a version alone.
fn after() -> Timestamp {
    Timestamp::from_unix(BEFORE + 86_400, 0).expect("a date inside the range of a timestamp")
}

/// The resync file of a bucket: the only object the status of a resync is kept on the drive.
fn resync_file(bucket: &str) -> String {
    pathx::join(&[BUCKET_META_PREFIX, bucket, REPLICATION_DIR, RESYNC_FILE_NAME])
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

/// The registered replica of `BUCKET`, resyncing under `reset` everything written before `before`.
fn target(reset: &str, before: Timestamp) -> admin_types::BucketTarget {
    admin_types::BucketTarget { arn: ARN.into(), endpoint: "replica.example.test".into(), target_bucket: "replica-bucket".into(), reset_id: reset.into(), reset_before_date: before, ..Default::default() }
}

/// A node coming up: a pool with no worker of its own, the leader lock its load takes, and the object
/// layer both the pool and that lock read.
struct Node {
    pool: Arc<ReplicationPool>,
    objects: Arc<SourceObjects>,
    /// The context of the leader lock routine of the node.
    lock_ctx: Ctx,
}

fn node(configs: BucketConfigs, registered: Option<admin_types::BucketTarget>) -> Node {
    let (app, _notices) = app_with_events();
    with_bucket_configs(app, configs);
    let objects = Arc::new(SourceObjects::default());
    app.infra.objects.svc_set(Some(objects.clone() as Arc<dyn ObjectLayer>));
    with_resync_metrics(app);
    let registry = with_replication_state(app);
    let (replica, _wire) = planned(Vec::new());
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
    let lock_ctx = Ctx::background();
    let lock = new_shared_lock(lock_ctx.clone(), objects.clone() as Arc<dyn ObjectLayer>, "replication-resync.lock".into(), app.infra.shared_lock_timeout.clone());
    *app.infra.leader_lock.write() = Some(lock);
    Node { pool, objects, lock_ctx }
}

impl Node {
    /// Whether this node keeps a resync status for `bucket` in memory.
    fn tracked(&self, bucket: &str) -> bool {
        self.pool.resyncer.status_map.lock().contains_key(bucket)
    }

    /// The status this node keeps in memory for one target of `BUCKET`.
    fn state(&self, arn: &str) -> TargetReplicationResyncStatus {
        self.pool.resyncer.status_map.lock().get(BUCKET).expect("the bucket is tracked").targets_map[arn].clone()
    }

    /// The listings this node asked the object layer for, as `bucket|prefix`.
    fn walks(&self) -> Vec<String> {
        self.objects.walks.lock().unwrap().clone()
    }

    /// Writes the status of a resync of `BUCKET` under `RESET` to the drive of the node, as a node
    /// that was resyncing before it stopped would have.
    async fn write_status(&self, status: ResyncStatusType) {
        let mut bucket_status = new_bucket_resync_status(BUCKET);
        bucket_status.targets_map.insert(ARN.into(), TargetReplicationResyncStatus { resync_id: RESET.into(), resync_before_date: stamp(), resync_status: status, bucket: BUCKET.into(), ..Default::default() });
        save_resync_status(&Ctx::background(), BUCKET, &bucket_status, self.objects.clone() as Arc<dyn ObjectLayer>).await.expect("the status of a resync is written to the drive");
        let file = resync_file(BUCKET);
        let written = self.objects.body_of(&file).expect("the status of a resync reached the drive");
        self.objects.store(ObjectInfo { name: file, ..Default::default() }, &written);
    }

    /// Loads the resync of `buckets`, as the node does when it comes up.
    async fn load(&self, buckets: &[&str]) {
        let buckets: Vec<String> = buckets.iter().map(|name| (*name).to_string()).collect();
        self.pool.load_resync(&Ctx::background(), &buckets, self.objects.clone() as Arc<dyn ObjectLayer>).await;
    }

    /// Waits until the node tracks `bucket`, which is the first thing its load routine does.
    async fn wait_until_tracked(&self, bucket: &str) -> bool {
        for _ in 0..100 {
            if self.tracked(bucket) {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        self.tracked(bucket)
    }
}

#[tokio::test]
async fn the_resync_of_a_node_that_has_no_object_layer_yet_is_refused() {
    let node = node(BucketConfigs::default(), None);
    let error = node.pool.init_resync(&Ctx::background(), vec![BUCKET.to_string()], None).unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized), "there is nothing to read the resync of a bucket from before the object layer of the node is there: {error}");
    assert!(node.walks().is_empty(), "no bucket of the node was listed");
    node.lock_ctx.cancel();
}

#[tokio::test]
async fn the_resync_init_of_a_node_with_an_object_layer_starts_the_routine_of_its_buckets() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    let ctx = Ctx::background();
    node.pool.init_resync(&ctx, vec![BUCKET.to_string()], Some(node.objects.clone() as Arc<dyn ObjectLayer>)).expect("a node with an object layer starts the resync routine of its buckets");
    assert!(node.wait_until_tracked(BUCKET).await, "the routine loaded the resync of the bucket it was given");
    assert!(node.walks().is_empty(), "the bucket holds no resync to resume, so it is never listed");
    ctx.cancel();
    node.lock_ctx.cancel();
}

#[tokio::test]
async fn the_resync_routine_of_a_node_lives_until_its_context_ends() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    let (pool, objects, ctx) = (node.pool.clone(), node.objects.clone() as Arc<dyn ObjectLayer>, Ctx::background());
    let routine_ctx = ctx.clone();
    let routine = tokio::spawn(async move { pool.start_resync_routine(&routine_ctx, vec![BUCKET.to_string()], objects).await });
    assert!(node.wait_until_tracked(BUCKET).await, "the routine loaded the resync of the bucket it was given");
    ctx.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(5), routine).await.expect("the routine outlived the context it was given").expect("the routine panicked");
    node.lock_ctx.cancel();
}

#[tokio::test]
async fn a_bucket_that_never_had_a_resync_is_tracked_with_an_empty_status() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    node.load(&[BUCKET]).await;

    let tracked = node.pool.resyncer.status_map.lock();
    let bucket = tracked.get(BUCKET).expect("the bucket of the node is tracked");
    assert!(bucket.targets_map.is_empty(), "the bucket has no resync file, so no target of it is resyncing");
    drop(tracked);
    assert!(node.walks().is_empty(), "a bucket with no resync to resume is never listed");
    node.lock_ctx.cancel();
}

#[tokio::test]
async fn a_bucket_whose_resync_file_cannot_be_read_is_left_out_of_the_resync_of_the_node() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    node.objects.unreadable.lock().unwrap().insert(resync_file(BUCKET));

    node.load(&[BUCKET, OTHER]).await;

    assert!(!node.tracked(BUCKET), "the node cannot read the status of the bucket, so it does not resync it");
    assert!(node.tracked(OTHER), "a bucket whose status can be read is still loaded");
    assert!(node.walks().is_empty(), "a bucket that was not loaded is never listed");
    node.lock_ctx.cancel();
}

/// A volume that is simply not there is an expected state of a node: the bucket is left out of the
/// resync of the load like any unreadable status, and the load goes on with the other buckets.
#[tokio::test]
async fn a_bucket_whose_resync_file_is_on_a_volume_that_is_gone_is_left_out_of_the_resync_of_the_node() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    node.objects.missing_volumes.lock().unwrap().insert(resync_file(BUCKET));

    node.load(&[BUCKET, OTHER]).await;

    assert!(!node.tracked(BUCKET), "the volume that holds the resync file of the bucket is gone, so the bucket is not resynced");
    assert!(node.tracked(OTHER), "a bucket whose volume the node has is still loaded");
    assert!(node.walks().is_empty(), "a bucket that was not loaded is never listed");
    node.lock_ctx.cancel();
}

#[tokio::test]
async fn the_resync_this_node_keeps_in_memory_is_newer_than_the_one_on_its_drive() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    node.write_status(RESYNC_FAILED).await;
    {
        let mut tracked = node.pool.resyncer.status_map.lock();
        let mut bucket_status = new_bucket_resync_status(BUCKET);
        bucket_status.targets_map.insert(ARN.into(), TargetReplicationResyncStatus { resync_id: RESET.into(), resync_before_date: stamp(), resync_status: RESYNC_CANCELED, bucket: BUCKET.into(), ..Default::default() });
        tracked.insert(BUCKET.to_string(), bucket_status);
    }

    node.load(&[BUCKET]).await;

    assert_eq!(node.state(ARN).resync_status, RESYNC_CANCELED, "a resync this node canceled after the file was written is not resumed from the disk");
    assert!(node.walks().is_empty(), "the canceled resync of the bucket is not run again");
    node.lock_ctx.cancel();
}

#[tokio::test]
async fn a_resync_that_stopped_on_the_drive_is_resumed_when_the_node_loads_its_buckets() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    node.write_status(RESYNC_FAILED).await;
    node.objects.walk_over(BUCKET, Vec::new());

    node.load(&[BUCKET]).await;

    assert_eq!(node.walks(), vec![format!("{BUCKET}|")], "the resync that did not finish is run over the listing of its bucket");
    assert_eq!(node.state(ARN).resync_status, RESYNC_COMPLETED, "the resumed resync went through the listing to its end");
    node.lock_ctx.cancel();
}

#[tokio::test]
async fn a_resync_that_ended_on_the_drive_is_not_resumed_by_the_node() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    node.write_status(RESYNC_COMPLETED).await;

    node.load(&[BUCKET]).await;

    assert_eq!(node.state(ARN).resync_status, RESYNC_COMPLETED, "a resync that completed is left as it is");
    assert!(node.walks().is_empty(), "the bucket of a completed resync is not listed again");
    node.lock_ctx.cancel();
}

/// A resync file that is there but is not a resync status at all: the node reads it, cannot make
/// sense of it, and leaves the bucket out of its resync like any status it cannot load.
#[tokio::test]
async fn a_bucket_whose_resync_file_is_not_a_resync_status_is_left_out_of_the_resync_of_the_node() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    node.objects.store(ObjectInfo { name: resync_file(BUCKET), ..Default::default() }, b"this is not a resync status at all");

    node.load(&[BUCKET, OTHER]).await;

    assert!(!node.tracked(BUCKET), "the resync file of the bucket is not a status the node reads, so the bucket is not resynced");
    assert!(node.tracked(OTHER), "the other bucket of the load is still loaded");
    assert!(node.walks().is_empty(), "a bucket whose status cannot be read is never listed");
    node.lock_ctx.cancel();
}

/// The routine of a node whose context had already ended when it was started: it still loads the
/// resync of every bucket it was given once, and then stops on its own instead of staying alive.
#[tokio::test]
async fn the_resync_routine_of_a_node_whose_context_already_ended_loads_its_buckets_once_and_stops() {
    let node = node(BucketConfigs::with_replication(BUCKET, config_to(&[ARN])), Some(target(RESET, after())));
    let ctx = Ctx::background();
    ctx.cancel();

    node.pool.init_resync(&ctx, vec![BUCKET.to_string(), OTHER.to_string()], Some(node.objects.clone() as Arc<dyn ObjectLayer>)).expect("a node with an object layer starts the resync routine of its buckets");
    assert!(node.wait_until_tracked(BUCKET).await, "the routine loaded the resync of the first bucket it was given");
    assert!(node.wait_until_tracked(OTHER).await, "the routine loaded the resync of the second bucket it was given");
    // The routine has nothing left to wait for: the context it was given was already over when it
    // started, so it ends by itself. These yields are the scheduler passes it needs to get there,
    // and the test runtime must not outlive it.
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    assert!(node.walks().is_empty(), "neither bucket holds a resync to resume, so neither is ever listed");
    node.lock_ctx.cancel();
}
