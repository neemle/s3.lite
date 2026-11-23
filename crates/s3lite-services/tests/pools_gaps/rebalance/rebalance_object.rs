use s3lite_services::cmd::{
    ErasureServerPools, PoolRebalanceControl, PoolRebalanceRunner, RebalSaveOpts, RebalStatus,
    RebalanceMeta, RebalanceStats,
};
use crate::fixture::{
    BUCKET, Cluster, DRIVES, V1, V2, V3, committed_in, delete_v1_from_first_pool,
    expire_noncurrent_after_a_day, once, once_when, payload,
};
use crate::warm::{register_tier, transition_in};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{ObjectOptions, ObjectRef, PartRef, ReadRequest, UploadRef};
use s3lite_services::admin_types::{TRACE_REBALANCE, TraceInfo};
use s3lite_types::cmd::CompletePart;
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use s3lite_testkit::services_server::reader_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use crate::rebalance::constants::{COMPLETED, DAY, STARTED};
use crate::rebalance::it_that::stop;
use crate::rebalance::trace::Trace;

/// Arms the rebalance metadata so that the first pool is far above the free space goal and the second one is not
/// taking part: all pools share one file system, so the free space cannot tell them apart.
pub(super) async fn arm(cluster: &Cluster) {
    arm_pool(cluster, 0).await;
}

/// The same for the pool given.
pub async fn arm_pool(cluster: &Cluster, pool: usize) {
    arm_buckets(cluster, pool, &[BUCKET]).await;
}

async fn arm_buckets(cluster: &Cluster, pool: usize, buckets: &[&str]) {
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let buckets: Vec<String> = buckets.iter().map(ToString::to_string).collect();
    pools.init_rebalance_meta(&ctx, &buckets).await.expect("the metadata of the rebalance");
    let mut meta = pools.rebal_meta.read().clone().expect("the metadata is remembered");
    meta.percent_free_goal = 0.9;
    for (index, stats) in meta.pool_stats.iter_mut().enumerate() {
        stats.as_mut().expect("statistics of a pool").participating = index == pool;
    }
    let rebalanced = meta.pool_stats[pool].as_mut().expect("statistics of the pool");
    rebalanced.info.status = STARTED;
    rebalanced.init_free_space = 0;
    rebalanced.init_capacity = 1 << 40;
    meta.save(&ctx, &*pools.server_pools[0]).await.expect("saved on the drives");
    *pools.rebal_meta.write() = Some(meta);
}

pub(super) fn status_of(cluster: &Cluster, pool: usize) -> RebalStatus {
    cluster.pools().rebal_meta.read().as_ref().expect("metadata").pool_stats[pool].as_ref().expect("statistics").info.status
}

pub(super) fn stats_of(cluster: &Cluster, pool: usize) -> RebalanceStats {
    cluster.pools().rebal_meta.read().as_ref().expect("metadata").pool_stats[pool].clone().expect("statistics")
}

/// The status of the first pool as the drives keep it.
async fn saved_status(cluster: &Cluster) -> RebalStatus {
    let mut saved = RebalanceMeta::default();
    saved.load(&Ctx::background(), &*cluster.pools().server_pools[0]).await.expect("the metadata on the drives");
    saved.pool_stats[0].as_ref().expect("statistics").info.status
}

/// Waits until the rebalance of the first pool has ended and its status is on the drives; returns the status.
pub(super) async fn wait_for_end(cluster: &Cluster) -> RebalStatus {
    for _ in 0..1200 {
        let status = status_of(cluster, 0);
        if status != STARTED && saved_status(cluster).await == status {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the rebalance did not end in two minutes");
}

pub(super) async fn rebalance(cluster: &Cluster) -> RebalStatus {
    arm(cluster).await;
    cluster.pools().arc().start_rebalance();
    wait_for_end(cluster).await
}

/// Whether the rebalance of the first pool completes.
pub async fn drain(cluster: &Cluster) -> bool {
    rebalance(cluster).await == COMPLETED
}

pub(super) fn trace_of(cluster: &Cluster) -> Trace {
    let (sender, events) = tokio::sync::mpsc::channel(10_000);
    let stop = tokio_util::sync::CancellationToken::new();
    cluster.server.app.tele.trace.subscribe(TRACE_REBALANCE, sender, stop.clone(), None).expect("subscribed");
    Trace { events, stop }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_moves_the_versions_and_the_markers_and_keeps_the_history_of_the_object() {
    let cluster = Cluster::start("pg-rebal-history", 2).await;
    cluster.put_version(0, "a", V1, 400).await;
    cluster.put_version(0, "a", V2, 300).await;
    let marker = cluster.marker_in(0, "a", 100).await;
    cluster.put_version(0, "b", V1, 200).await;
    cluster.put_version(0, "m", V1, 80).await;
    let lone_marker = cluster.marker_in(0, "m", 50).await;
    let mut trace = trace_of(&cluster);

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    assert!(!cluster.has_entry(0, "a") && !cluster.has_entry(0, "b") && !cluster.has_entry(0, "m"), "the pool keeps nothing");
    assert!(cluster.holds(1, "a", V1).await && cluster.holds(1, "a", V2).await && cluster.holds(1, "b", V1).await);
    for (object, marker) in [("a", &marker), ("m", &lone_marker)] {
        let answer = cluster.get_in(1, object, &marker.version_id).await.expect_err("a marker answers with an error");
        assert!(s3lite_errkit::find::<_, s3lite_types::cmd::MethodNotAllowed>(&answer).is_some(), "{object}: {answer:#}");
    }
    assert!(cluster.info("a", "").await.is_err(), "the marker still hides the object");
    let stats = stats_of(&cluster, 0);
    assert_eq!((stats.num_objects, stats.num_versions), (3, 6), "{stats:?}");
    assert_eq!(stats.rebalanced_buckets, vec![BUCKET.to_string()]);
    assert!(stats.buckets.is_empty() && stats.bytes > 0, "{stats:?}");

    let events = trace.collect();
    let named = |function: &str| events.iter().filter(|event| event.func_name == format!("rebalance.{function} (pool-id=0)")).count();
    assert_eq!(named("RebalanceBuckets"), 1, "{events:?}");
    assert_eq!(named("RebalanceBucket"), 1);
    assert!(named("RebalanceObject") >= 6, "one step for each version");
    assert!(named("RebalanceRemoveObject") >= 3, "one cleanup for each object");
    assert!(named("SaveMetadata") >= 1);
    let step = events.iter().find(|event| event.func_name.starts_with("rebalance.RebalanceObject") && event.path.starts_with(&format!("{BUCKET} b "))).expect("the step of b");
    assert!(step.error.is_empty() && step.bytes > 0, "{step:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_ilm_expires_is_expired_and_not_moved_by_a_rebalance() {
    let cluster = Cluster::start("pg-rebal-expiry", 2).await;
    cluster.set_lifecycle(&expire_noncurrent_after_a_day("old")).await;
    cluster.put_version(0, "x", V1, 20 * DAY).await;
    cluster.put_version(0, "x", V2, 10 * DAY).await;
    cluster.put_version(0, "only", V3, 20 * DAY).await;
    let mut trace = trace_of(&cluster);

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    assert!(!cluster.holds(0, "x", V1).await && !cluster.holds(1, "x", V1).await, "the expired version is gone from both pools");
    assert!(cluster.holds(1, "x", V2).await && cluster.holds(1, "only", V3).await, "what does not expire is moved");
    assert!(!cluster.has_entry(0, "x") && !cluster.has_entry(0, "only"));
    let skipped = trace.collect().into_iter().filter(|event| event.error.contains("ILM expired object/version will be skipped")).count();
    assert_eq!(skipped, 1, "the expired version is traced as skipped");
}

#[tokio::test(flavor = "multi_thread")]
async fn in_an_unversioned_bucket_a_rebalance_expires_the_object_that_a_rule_expires_and_moves_the_rest() {
    let cluster = Cluster::start_unversioned("pg-rebal-null-expiry", 2).await;
    cluster.set_lifecycle(r#"<LifecycleConfiguration><Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#).await;
    cluster.put_null(0, "stale", 20 * DAY).await;
    cluster.put_null(0, "fresh", 10).await;

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    assert!(cluster.info("stale", "").await.is_err(), "the expired object is gone");
    assert!(!cluster.has_entry(0, "stale") && !cluster.has_entry(1, "stale"));
    assert!(cluster.has_entry(1, "fresh") && !cluster.has_entry(0, "fresh"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_that_expires_every_version_of_an_object_expires_it_in_a_rebalance() {
    let cluster = Cluster::start("pg-rebal-expire-all", 2).await;
    cluster.set_lifecycle(r#"<LifecycleConfiguration><Rule><ID>all</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule></LifecycleConfiguration>"#).await;
    cluster.put_version(0, "x", V1, 20 * DAY).await;
    cluster.put_version(0, "x", V2, 10 * DAY).await;
    cluster.put_version(0, "kept", V3, 100).await;

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    for pool in 0..2 {
        assert!(!cluster.holds(pool, "x", V1).await && !cluster.holds(pool, "x", V2).await, "pool {pool}: every version of the object is gone");
    }
    assert!(cluster.holds(1, "kept", V3).await, "an object that has not expired is moved");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_in_a_warm_tier_stays_in_its_pool_while_the_versions_after_it_move() {
    let cluster = Cluster::start("pg-rebal-tiered", 2).await;
    let tier = register_tier(&cluster);
    let cold = cluster.put_version(0, "mixed", V1, 300).await;
    transition_in(&cluster, 0, "mixed", &cold).await;
    cluster.put_version(0, "mixed", V2, 200).await;
    let lone = cluster.put_version(0, "lone", V1, 300).await;
    transition_in(&cluster, 0, "lone", &lone).await;
    let mut trace = trace_of(&cluster);

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    assert!(cluster.holds(0, "mixed", V1).await && !cluster.holds(1, "mixed", V1).await, "the tiered version stays");
    assert!(cluster.holds(1, "mixed", V2).await && !cluster.holds(0, "mixed", V2).await, "the hot version moves");
    assert!(cluster.has_entry(0, "lone") && !cluster.has_entry(1, "lone"));
    assert_eq!(tier.holds(), 2, "the tier keeps its objects");
    let skipped = trace.collect().into_iter().filter(|event| event.error.contains("ILM Tiered version will be skipped")).count();
    assert_eq!(skipped, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_multipart_object_moves_with_its_parts_and_its_etag() {
    let cluster = Cluster::start_unversioned("pg-rebal-multipart", 2).await;
    let (ctx, pool) = (Ctx::background(), &cluster.pools().server_pools[0]);
    let upload = pool.new_multipart_upload(&ctx, BUCKET, "big", ObjectOptions::default()).await.expect("upload").upload_id;
    let (first, second) = (payload(5 * 1024 * 1024 + 17), payload(1000));
    let mut parts = Vec::new();
    for (number, data) in [(1, &first), (2, &second)] {
        let part = pool.put_object_part(PartRef { upload: UploadRef::new(BUCKET, "big", &upload), part_id: number }, &mut reader_of(data), ObjectOptions::default()).await.expect("part");
        parts.push(CompletePart { part_number: part.part_number, e_tag: part.e_tag.clone(), ..Default::default() });
    }
    let written = pool.complete_multipart_upload(UploadRef::new(BUCKET, "big", &upload), parts, ObjectOptions::default()).await.expect("completed");
    assert!(written.e_tag.ends_with("-2"), "{}", written.e_tag);

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    assert!(!cluster.has_entry(0, "big") && cluster.has_entry(1, "big"));
    let moved = cluster.info("big", "").await.expect("the moved object");
    assert_eq!((moved.e_tag.clone(), moved.size, moved.parts.len()), (written.e_tag, written.size, 2));
    let mut body = first;
    body.extend_from_slice(&second);
    let mut reader = cluster.objects().get_object_n_info(&ctx, ObjectRef::new(BUCKET, "big"), ReadRequest { rs: None, headers: Default::default() }, ObjectOptions::default()).await.expect("reader");
    let mut read = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut reader, &mut read).await.expect("body");
    assert!(read == body, "the bytes of the parts are the same");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tags_of_a_moved_object_stay_with_it() {
    let cluster = Cluster::start_unversioned("pg-rebal-tags", 2).await;
    cluster.put_null(0, "tagged", 10).await;
    cluster.pools().server_pools[0].put_object_tags(ObjectRef::new(BUCKET, "tagged"), "color=blue&size=xl", ObjectOptions::default()).await.expect("tags");

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    assert!(cluster.has_entry(1, "tagged") && !cluster.has_entry(0, "tagged"));
    let tags = cluster.info("tagged", "").await.expect("object").user_tags;
    assert_eq!(tags, "color=blue&size=xl");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_that_cannot_be_written_to_the_other_pool_stays_where_it_is() {
    let cluster = Cluster::start_unversioned("pg-rebal-write-fails", 2).await;
    let written = cluster.put_null(0, "stuck", 10).await;
    cluster.break_pool(1, Op::RenameData);
    let mut trace = trace_of(&cluster);

    assert_eq!(rebalance(&cluster).await, COMPLETED, "an object that cannot move does not fail the rebalance");

    assert!(cluster.has_entry(0, "stuck") && !cluster.has_entry(1, "stuck"));
    assert_eq!(cluster.info("stuck", "").await.expect("object").size, written.size);
    let stats = stats_of(&cluster, 0);
    assert_eq!((stats.num_objects, stats.num_versions, stats.bytes), (0, 0, 0), "{stats:?}");
    let failed = trace.collect().into_iter().filter(|event| event.func_name.starts_with("rebalance.RebalanceObject") && !event.error.is_empty()).count();
    assert_eq!(failed, 3, "the move is tried three times");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pool_whose_drives_cannot_be_listed_moves_nothing_and_loses_nothing() {
    let cluster = Cluster::start_unversioned("pg-rebal-no-listing", 2).await;
    cluster.put_null(0, "kept", 10).await;
    cluster.break_pool(0, Op::DiskInfo);

    assert_eq!(rebalance(&cluster).await, COMPLETED);

    cluster.faults.clear();
    assert!(cluster.has_entry(0, "kept") && !cluster.has_entry(1, "kept"));
    assert!(cluster.info("kept", "").await.is_ok());
}
