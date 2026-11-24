//! What the replication asks of the source before it sends a delete marker, how the deletes of a resync reach the pool, and the targets
//! a read is proxied to.
use crate::delete_run::delete_task;
use crate::object_run::DATA;
use crate::prelude::*;
use crate::replication::{Replication, SOURCE};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marker_is_current_while_it_is_the_version_it_was_queued_for_and_stale_when_it_is_gone_or_another_one() {
    let replication = Replication::start("creation-state").await;
    let (app, ctx, objects) = (replication.server.app, Ctx::background(), replication.server.objects());
    replication.put("obj", DATA).await;
    replication.wait_for_status("obj", "COMPLETED").await;
    let task = delete_task(&replication, "obj", "").await;
    assert_eq!(delete_marker_creation_state(&app.buckets, &ctx, objects.clone(), &task).await, CREATION_CURRENT);

    // a task that names no marker finds the marker on top: that is not the version it was queued for
    let mut unnamed = task.clone();
    unnamed.deleted_object.delete_marker_version_id = String::new();
    assert_eq!(delete_marker_creation_state(&app.buckets, &ctx, objects.clone(), &unnamed).await, CREATION_STALE);

    // the marker is purged below another version, and from an object that has nothing else
    let options = ObjectOptions { versioned: true, version_id: task.deleted_object.delete_marker_version_id.clone(), ..Default::default() };
    ObjectLayer::delete_object(&*objects, &ctx, SOURCE, "obj", options).await.expect("the marker is purged");
    assert_eq!(delete_marker_creation_state(&app.buckets, &ctx, objects.clone(), &task).await, CREATION_STALE);
    let data = replication.server.put_object(SOURCE, "solo", DATA).await;
    let solo = delete_task(&replication, "solo", "").await;
    for version_id in [solo.deleted_object.delete_marker_version_id.clone(), data.version_id.clone()] {
        let options = ObjectOptions { versioned: true, version_id, ..Default::default() };
        ObjectLayer::delete_object(&*objects, &ctx, SOURCE, "solo", options).await.expect("the version is purged");
    }
    assert_eq!(delete_marker_creation_state(&app.buckets, &ctx, objects, &solo).await, CREATION_STALE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_is_proxied_to_the_targets_of_the_rules_unless_the_request_forbids_it() {
    let replication = Replication::start("creation-proxy-targets").await;
    let (app, ctx) = (replication.server.app, Ctx::background());
    let found = get_proxy_targets(app, &ctx, SOURCE, "obj", &ObjectOptions::default()).await;
    assert_eq!(found.targets.len(), 1);
    assert!(get_proxy_targets(app, &ctx, SOURCE, "obj", &ObjectOptions { proxy_request: true, ..Default::default() }).await.targets.is_empty());
    replication.server.make_bucket("plain").await;
    assert!(get_proxy_targets(app, &ctx, "plain", "obj", &ObjectOptions::default()).await.targets.is_empty(), "a bucket without a configuration");
    assert!(get_proxy_targets(app, &ctx, "no-such-bucket", "obj", &ObjectOptions::default()).await.targets.is_empty());
}
