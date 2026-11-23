//! The file of the resync status of a bucket on the drives, and which resyncs a restarted node picks up.
use crate::bed::pool_of;
use crate::prelude::Result;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_ctx::Ctx;
use s3lite_notify::internal::event::target;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::bucket_replication::load_bucket_resync_metadata;
use s3lite_replication::bucket_replication_utils::BucketReplicationResyncStatus;
use s3lite_service_core::cmd::{ObjectIO, save_config};
use s3lite_service_core::cmd::hub_ports::ReplicationResync;
use s3lite_service_core::cmd::replication_types::{
    RESYNC_COMPLETED, RESYNC_FAILED, RESYNC_STARTED, ResyncStatusType,
    TargetReplicationResyncStatus,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::replication::{Replication, SOURCE, eventually};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::time::Duration;

fn in_a_day() -> Timestamp {
    Timestamp(chrono::Utc::now() + chrono::Duration::days(1))
}

fn file_path(bucket: &str) -> String {
    format!("buckets/{bucket}/.replication/resync.bin")
}

async fn write_file(replication: &Replication, bucket: &str, bytes: &[u8]) {
    save_config(&Ctx::background(), &replication.server.objects(), &file_path(bucket), bytes).await.expect("the file is stored");
}

/// A file of the status of the one target of the source bucket, with the header the node writes.
fn status_file(replication: &Replication, resync_id: &str, status: ResyncStatusType, version: i32) -> Vec<u8> {
    let target = TargetReplicationResyncStatus { resync_id: resync_id.to_string(), resync_status: status, resync_before_date: in_a_day(), start_time: Timestamp::now(), bucket: SOURCE.to_string(), ..Default::default() };
    let brs = BucketReplicationResyncStatus { version, targets_map: HashMap::from([(replication.arn.clone(), target)]), id: 1, last_update: Timestamp::now() };
    brs.marshal_msg(vec![1u8, 0, 1, 0]).unwrap()
}

async fn loaded(replication: &Replication, bucket: &str) -> Result<BucketReplicationResyncStatus> {
    load_bucket_resync_metadata(&Ctx::background(), bucket, replication.server.objects()).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_status_of_a_resync_is_read_back_from_the_drives_and_a_file_that_cannot_be_read_says_why() {
    let replication = Replication::start("resync-file").await;
    let fresh = loaded(&replication, SOURCE).await.expect("a bucket that never was resynced");
    assert!(fresh.targets_map.is_empty() && fresh.version == 1);

    write_file(&replication, SOURCE, &[]).await;
    assert!(loaded(&replication, SOURCE).await.expect("an empty file").targets_map.is_empty());

    write_file(&replication, SOURCE, &[1, 0, 1, 0]).await;
    assert!(loaded(&replication, SOURCE).await.unwrap_err().to_string().contains("no data"), "a header without a status");
    write_file(&replication, SOURCE, &[9, 0, 1, 0, 0xc0]).await;
    assert!(loaded(&replication, SOURCE).await.unwrap_err().to_string().contains("unknown format: 9"));
    write_file(&replication, SOURCE, &[1, 0, 9, 0, 0xc0]).await;
    assert!(loaded(&replication, SOURCE).await.unwrap_err().to_string().contains("unknown version: 9"));
    write_file(&replication, SOURCE, &status_file(&replication, "other", RESYNC_STARTED, 7)).await;
    assert!(loaded(&replication, SOURCE).await.unwrap_err().to_string().contains("unexpected resync meta version: 7"));

    write_file(&replication, SOURCE, &status_file(&replication, "stored", RESYNC_FAILED, 1)).await;
    let read = loaded(&replication, SOURCE).await.expect("the status as it was saved");
    let target = &read.targets_map[&replication.arn];
    assert_eq!((target.resync_id.as_str(), target.resync_status), ("stored", RESYNC_FAILED));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_skips_the_bucket_whose_status_file_is_unreadable_and_loads_the_others() {
    let replication = Replication::start("resync-skip").await;
    replication.server.make_bucket("plain").await;
    let (pool, objects) = (pool_of(&replication.server), replication.server.objects());
    write_file(&replication, SOURCE, &[9, 0, 1, 0, 0xc0]).await;

    let ctx = Ctx::background().child();
    pool.init_resync(&ctx, vec![SOURCE.to_string(), "no-such-bucket".to_string(), "plain".to_string()], Some(objects)).expect("the routine starts");
    eventually("the status of the bucket that can be read", || pool.resyncer.status_map.lock().contains_key("plain")).await;
    let loaded = pool.resyncer.status_map.lock();
    assert!(!loaded.contains_key(SOURCE), "no status for a bucket whose file cannot be read");
    drop(loaded);
    ctx.cancel();

    pool.delete_resync_metadata(&Ctx::background(), "plain").await;
    assert!(!pool.resyncer.status_map.lock().contains_key("plain"), "the status of a bucket is forgotten with its metadata");
    assert!(pool.init_resync(&Ctx::background(), vec!["plain".to_string()], None).is_err(), "without an object layer there is nothing to load");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_status_in_memory_wins_over_the_file_when_the_resyncs_are_resumed() {
    let replication = Replication::start("resync-memory").await;
    for name in ["a", "b"] {
        replication.server.put_object(SOURCE, name, format!("data of {name}").as_bytes()).await;
    }
    let (pool, objects) = (pool_of(&replication.server), replication.server.objects());
    // the file says the resync of the target ended; a start that came after it is in memory
    write_file(&replication, SOURCE, &status_file(&replication, "from-the-file", RESYNC_COMPLETED, 1)).await;
    let in_memory = BucketReplicationResyncStatus {
        version: 1,
        targets_map: HashMap::from([(replication.arn.clone(), TargetReplicationResyncStatus { resync_id: "in-memory".to_string(), resync_status: RESYNC_STARTED, resync_before_date: in_a_day(), start_time: Timestamp::now(), bucket: SOURCE.to_string(), ..Default::default() })]),
        id: 2,
        last_update: Timestamp::now(),
    };
    pool.resyncer.status_map.lock().insert(SOURCE.to_string(), in_memory);

    let ctx = Ctx::background().child();
    pool.init_resync(&ctx, vec![SOURCE.to_string()], Some(objects)).expect("the routine starts");
    eventually("the end of the resync of memory", || pool.resyncer.status_map.lock().get(SOURCE).and_then(|status| status.targets_map.get(&replication.arn)).is_some_and(|target| target.resync_id == "in-memory" && target.resync_status == RESYNC_COMPLETED)).await;
    eventually("the objects on the remote", || replication.remote.latest("a").is_some() && replication.remote.latest("b").is_some()).await;
    ctx.cancel();
    tokio::time::sleep(Duration::from_millis(100)).await;
}
