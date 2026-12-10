//! The control of the resync of a target: the registration and the cancel of a run, the status the run keeps and saves, the runs that
//! end before or while they walk the bucket, and the calls that start a resync or ask for the difference of a bucket.
use crate::bed::{target_of, target_system};
use crate::object_run::{DATA, rules_naming};
use crate::prelude::*;
use crate::remote_s3::RemoteS3;
use crate::replication::{Replication, SOURCE, eventually};
use s3lite_services::internal::bucket::replication as bucket_replication;
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

mod resync_run_status;

const UNHELD: &str = "arn:s3lite:replication::ffffffff-ffff-4fff-8fff-ffffffffffff:dst";
const VERSIONING_ENABLED: &str = "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>Enabled</Status></VersioningConfiguration>";

fn in_a_day() -> Timestamp {
    Timestamp(chrono::Utc::now() + chrono::Duration::days(1))
}

fn pool_of(replication: &Replication) -> Arc<ReplicationPool> {
    replication.server.app.repl.pool_now().expect("the replication pool")
}

fn options(bucket: &str, arn: &str, resync_id: &str) -> ResyncOpts {
    ResyncOpts { bucket: bucket.to_string(), arn: arn.to_string(), resync_id: resync_id.to_string(), resync_before: in_a_day() }
}

fn state_of(options: &ResyncOpts, status: ResyncStatusType) -> TargetReplicationResyncStatus {
    TargetReplicationResyncStatus {
        resync_id: options.resync_id.clone(),
        resync_status: status,
        resync_before_date: options.resync_before,
        start_time: Timestamp::now(),
        bucket: options.bucket.clone(),
        ..Default::default()
    }
}

/// What the status of the bucket holds for the run of `options` before it starts.
fn announce(pool: &ReplicationPool, options: &ResyncOpts, status: ResyncStatusType) {
    pool.resyncer.status_map.lock().insert(
        options.bucket.clone(),
        BucketReplicationResyncStatus { version: 1, targets_map: HashMap::from([(options.arn.clone(), state_of(options, status))]), id: 1, last_update: Timestamp::now() },
    );
}

fn status_of(pool: &ReplicationPool, options: &ResyncOpts) -> Option<ResyncStatusType> {
    pool.resyncer.status_map.lock().get(&options.bucket).and_then(|status| status.targets_map.get(&options.arn)).map(|state| state.resync_status)
}

/// A bucket with versioning and a target of its own at the remote of the bed; no replication configuration yet.
async fn bucket_with_target(replication: &Replication, remote: &RemoteS3, remote_bucket: &str, bucket: &str) -> String {
    let (ctx, server) = (Ctx::background(), &replication.server);
    server.make_bucket(bucket).await;
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    metadata.update(&ctx, bucket, "versioning.xml", VERSIONING_ENABLED.as_bytes().to_vec()).await.expect("versioning");
    let mut target = target_of(remote, remote_bucket);
    target.source_bucket = bucket.to_string();
    let targets = target_system(server);
    let (arn, _) = targets.get_remote_arn(bucket, Some(&target), "deployment");
    target.arn = arn.clone();
    targets.set_target(&ctx, bucket, &target, false).await.expect("the remote bucket is reachable and versioned");
    arn
}

async fn set_config(replication: &Replication, bucket: &str, xml: String) {
    let metadata = replication.server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    metadata.update(&Ctx::background(), bucket, "replication.xml", xml.into_bytes()).await.expect("replication config");
}

async fn take_every_worker(pool: &ReplicationPool) {
    while pool.resyncer.worker_ch_rx.lock().await.try_recv().is_ok() {}
}

fn options_of(id: &str, arn: &str) -> ResyncOpts {
    options(SOURCE, arn, id)
}
