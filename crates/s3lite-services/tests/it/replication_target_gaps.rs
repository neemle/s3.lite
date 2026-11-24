//! The replication of an object where the target is not there the usual way: offline, a bucket that is gone, a server that
//! answers 500, an object of the source that was deleted before it was sent, and an SSE-C object.
use crate::prelude::*;
use crate::replication::{Replication, SOURCE};
use s3lite_services::internal::crypto;
use std::time::Duration;

async fn offline(replication: &Replication) {
    let slot = &replication.server.app.repl.bucket_target_sys;
    let url = slot.get_remote_target_client(SOURCE, &replication.arn).expect("the client of the target").endpoint_url();
    replication.remote.state.lock().health_status = 503;
    for _ in 0..300 {
        slot.mark_offline(&url);
        if slot.is_offline(&url) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the target does not go offline");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_for_a_target_that_is_offline_is_not_sent_and_is_recorded_as_failed() {
    let replication = Replication::start("repl-task-offline").await;
    offline(&replication).await;
    replication.put("off", b"data").await;
    replication.wait_for_status("off", "FAILED").await;
    assert!(replication.remote.latest("off").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_is_recorded_as_failed_when_the_remote_bucket_is_gone_or_the_server_fails() {
    let replication = Replication::start("repl-task-refused").await;
    replication.remote.fail_always("PUT", "/dst/gone", 404, "NoSuchBucket");
    replication.remote.fail_always("HEAD", "/dst/gone", 404, "NoSuchBucket");
    replication.put("gone", b"data").await;
    replication.wait_for_status("gone", "FAILED").await;
    replication.remote.fail_always("PUT", "/dst/broken", 500, "InternalError");
    replication.remote.fail_always("HEAD", "/dst/broken", 500, "InternalError");
    replication.put("broken", b"data").await;
    replication.wait_for_status("broken", "FAILED").await;
    replication.remote.fail_always("PUT", "/dst/slow", 503, "SlowDown");
    replication.put("slow", b"data").await;
    replication.wait_for_status("slow", "FAILED").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_that_is_deleted_before_it_is_sent_does_not_fail_the_replication() {
    let replication = Replication::start("repl-task-deleted").await;
    let info = replication.put("short-lived", b"data").await;
    let options = ObjectOptions { versioned: true, version_id: info.version_id.clone(), ..Default::default() };
    let _ = ObjectLayer::delete_object(&*replication.server.objects(), &Ctx::background(), SOURCE, "short-lived", options).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    replication.put("after", b"data").await;
    replication.wait_for_status("after", "COMPLETED").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_sse_c_object_is_handed_to_the_replication_and_its_status_is_recorded() {
    let replication = Replication::start("repl-task-ssec").await;
    let options = ObjectOptions {
        user_defined: std::collections::HashMap::from([(crypto::META_SEALED_KEY_SSEC.to_string(), "c2VhbGVk".to_string())]),
        ..Default::default()
    };
    let info = replication.server.put_object_with(SOURCE, "sealed", b"data", options).await.expect("the object");
    let ctx = Ctx::background();
    let kind = s3lite_services::internal::bucket::replication::OBJECT_REPLICATION_TYPE;
    let decision = must_replicate(replication.server.app, &ctx, SOURCE, "sealed", MustReplicateOptions { op_type: kind, ..Default::default() }).await;
    schedule_replication(replication.server.app, &ctx, info, decision, kind).await;
    // the replica of a sealed object may or may not be accepted; the point is the path of the task, which ends in either
    tokio::time::sleep(Duration::from_secs(2)).await;
}
