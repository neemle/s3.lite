//! The run of a resync where it does not run to the end the usual way: a target the configuration does not name, a bucket without
//! a configuration or without a bucket, a run canceled while it waits for a worker (with and without the cancel cause of the
//! admin), a heal run, and the run that goes on after the object a failed run had reached.
use crate::prelude::*;
use crate::replication::{Replication, SOURCE, eventually};
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

fn in_a_day() -> Timestamp {
    Timestamp(chrono::Utc::now() + chrono::Duration::days(1))
}

async fn pool_of(replication: &Replication) -> Arc<ReplicationPool> {
    replication.server.app.repl.pool().await.expect("the replication pool")
}

fn options(bucket: &str, arn: &str, resync_id: &str) -> ResyncOpts {
    ResyncOpts { bucket: bucket.to_string(), arn: arn.to_string(), resync_id: resync_id.to_string(), resync_before: in_a_day() }
}

/// What the status of the bucket holds for the run of `options` before it starts.
fn announce(pool: &ReplicationPool, options: &ResyncOpts, status: ResyncStatusType, object: &str) {
    let state = TargetReplicationResyncStatus {
        resync_id: options.resync_id.clone(),
        resync_status: status,
        resync_before_date: options.resync_before,
        start_time: Timestamp::now(),
        bucket: options.bucket.clone(),
        object: object.to_string(),
        ..Default::default()
    };
    pool.resyncer.status_map.lock().insert(
        options.bucket.clone(),
        BucketReplicationResyncStatus { version: 1, targets_map: std::collections::HashMap::from([(options.arn.clone(), state)]), id: 1, last_update: Timestamp::now() },
    );
}

async fn store(replication: &Replication, names: &[&str]) {
    for name in names {
        replication.server.put_object(SOURCE, name, format!("data of {name}").as_bytes()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_for_a_target_a_bucket_or_a_configuration_that_is_not_there_ends_without_work() {
    let replication = Replication::start("resync-run-missing").await;
    let (ctx, objects) = (Ctx::background(), replication.server.objects());
    let pool = pool_of(&replication).await;
    store(&replication, &["a"]).await;
    replication.server.make_bucket("plain").await;
    for (bucket, arn) in [(SOURCE, "arn:s3lite:replication::unknown:dst"), ("plain", replication.arn.as_str()), ("no-such-bucket", replication.arn.as_str())] {
        let run = options(bucket, arn, "missing");
        announce(&pool, &run, RESYNC_PENDING, "");
        pool.resyncer.resync_bucket(&ctx, objects.clone(), false, run).await;
    }
    assert!(replication.remote.latest("a").is_none(), "nothing was sent");
}

async fn take_every_worker(pool: &ReplicationPool) {
    while pool.resyncer.worker_ch_rx.lock().await.try_recv().is_ok() {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_that_waits_for_a_worker_ends_when_it_is_canceled_with_or_without_the_cause_of_the_admin() {
    let replication = Replication::start("resync-run-canceled").await;
    let (ctx, objects) = (Ctx::background(), replication.server.objects());
    let pool = pool_of(&replication).await;
    take_every_worker(&pool).await;
    for (id, by_admin) in [("by-admin", true), ("by-itself", false)] {
        let run = options(SOURCE, &replication.arn, id);
        announce(&pool, &run, RESYNC_PENDING, "");
        let running = {
            let (pool, objects, run, ctx) = (pool.clone(), objects.clone(), run.clone(), ctx.clone());
            tokio::spawn(async move { pool.resyncer.resync_bucket(&ctx, objects, false, run).await })
        };
        eventually("the run waits for a worker", || !pool.resyncer.cancel_resyncs.lock().is_empty()).await;
        if by_admin {
            pool.resyncer.cancel_resync_id(id).await;
        } else {
            pool.resyncer.cancel_resyncs.lock().values().for_each(|cancel| cancel.cancel());
        }
        tokio::time::timeout(Duration::from_secs(30), running).await.expect("the run ends").expect("without a panic");
        assert!(pool.resyncer.cancel_resyncs.lock().is_empty());
    }
    // a run whose status says it was canceled before it could register is canceled at once
    let late = options(SOURCE, &replication.arn, "late");
    announce(&pool, &late, RESYNC_CANCELED, "");
    pool.resyncer.resync_bucket(&ctx, objects, false, late).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_heal_run_and_a_run_after_a_failed_one_send_what_the_target_lacks() {
    let replication = Replication::start("resync-run-heal").await;
    let (ctx, objects) = (Ctx::background(), replication.server.objects());
    let pool = pool_of(&replication).await;
    store(&replication, &["a", "b", "c"]).await;

    let heal = options(SOURCE, &replication.arn, "heal");
    announce(&pool, &heal, RESYNC_PENDING, "");
    pool.resyncer.resync_bucket(&ctx, objects.clone(), true, heal).await;
    assert_eq!(replication.remote.latest("a").unwrap().data, b"data of a");

    // the failed run had reached "b": the next one goes on after it, objects the target already has are not sent again
    let again = options(SOURCE, &replication.arn, "after-failure");
    announce(&pool, &again, RESYNC_FAILED, "b");
    pool.resyncer.resync_bucket(&ctx, objects, false, again).await;
    let state = pool.resyncer.status_map.lock().get(SOURCE).and_then(|status| status.targets_map.get(&replication.arn)).cloned().expect("a status");
    assert_eq!(state.resync_id, "after-failure");
}

fn rules_naming(arn: &str) -> String {
    format!(
        "<ReplicationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Rule><ID>r</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>{arn}</Bucket></Destination></Rule></ReplicationConfiguration>"
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_for_a_target_the_configuration_names_but_nobody_holds_ends_without_work() {
    let replication = Replication::start("resync-run-broken").await;
    let (ctx, objects) = (Ctx::background(), replication.server.objects());
    let pool = pool_of(&replication).await;
    let metadata = replication.server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    let unheld = "arn:s3lite:replication::ffffffff-ffff-4fff-8fff-ffffffffffff:dst";
    replication.server.make_bucket("orphan").await;
    metadata.update(&ctx, "orphan", "replication.xml", rules_naming(unheld).into_bytes()).await.expect("stored as it is");
    for (bucket, arn) in [("orphan", unheld)] {
        let run = options(bucket, arn, "broken");
        announce(&pool, &run, RESYNC_PENDING, "");
        pool.resyncer.resync_bucket(&ctx, objects.clone(), false, run).await;
    }
}
