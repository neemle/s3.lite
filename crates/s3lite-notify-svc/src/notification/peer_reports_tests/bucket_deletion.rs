use super::{acknowledgement, control_plane::connected_system, grid, replication_reports::install_local_stats};
use crate::{AppState, NotificationHandle, NotificationRules, internal::event, new_event_notifier};
use s3lite_ctx::Ctx;
use s3lite_metacache::{DefaultMetacacheHost, cmd::MetacacheManager};
use std::sync::Arc;

mod bucket_caches;

use bucket_caches::BucketCaches;

fn install_notifications(app: &'static AppState, ctx: &Ctx) -> Arc<crate::EventNotifier> {
    let notifier = Arc::new(new_event_notifier(ctx, app));
    let target = event::TargetID {
        id: "archive".into(),
        name: "webhook".into(),
    };
    for bucket in ["photos", "videos"] {
        notifier.add_rules_map(
            bucket,
            event::new_rules_map(&[event::OBJECT_CREATED_PUT], "*", target.clone()),
        );
        app.tele.bucket_conn_stats.inc_s3_input_bytes(bucket, 1024);
        app.tele.bucket_http_stats.update_http_stats(bucket, "PutObject", None);
    }
    app.notify.event_notifier.svc_set(Some(notifier.clone()));
    notifier
}

fn assert_only_video_counters_remain(app: &AppState) {
    let traffic = app.tele.bucket_conn_stats.get_s3_in_out_bytes().unwrap();
    assert_eq!(traffic.len(), 1);
    assert_eq!(traffic["videos"].in_, 1024);
    let http = app.tele.bucket_http_stats.http_stats.read();
    assert_eq!(http.len(), 1);
    assert_eq!(http["videos"].current_s3_requests.get_value("PutObject"), 1);
}

#[tokio::test]
async fn deleting_bucket_metadata_clears_its_local_caches_and_notifies_the_peer() {
    let (sys, ctx, task) = connected_system(vec![acknowledgement(
        grid::HANDLER_DELETE_BUCKET_METADATA,
        &[("bucket", "photos")],
    )])
    .await;
    let app = sys.deps.process;
    let caches = BucketCaches::install(app);
    let replication = install_local_stats(app);
    let notifier = install_notifications(app, &ctx);
    let manager = MetacacheManager::new(Arc::new(DefaultMetacacheHost));
    let old_listing = manager.get_bucket(&ctx, "photos").await;
    app.infra.metacache.svc_set(Some(manager.clone()));

    let hub: &dyn NotificationHandle = &sys;
    hub.delete_bucket_metadata(&ctx, "photos").await;
    assert_eq!(*caches.metadata.read(), ["videos".into()].into());
    assert_eq!(*caches.targets.read(), ["videos".into()].into());
    assert!(replication.buckets.read().is_empty());
    let rules = notifier.bucket_rules_map.read();
    assert_eq!(rules.len(), 1);
    assert!(rules.contains_key("videos"));
    drop(rules);
    assert_only_video_counters_remain(app);
    assert!(!Arc::ptr_eq(&old_listing, &manager.get_bucket(&ctx, "photos").await));
    ctx.cancel();
    task.await.unwrap();
}
