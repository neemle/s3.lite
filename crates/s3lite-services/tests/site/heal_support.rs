//! What the healing tests share: the loop that runs until something is healed.
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{BucketOptions, ObjectLayer};
use s3lite_services::cmd::HealSchedule;
use s3lite_testkit::site_pair::SiteNode;
use std::future::Future;
use std::time::Duration;

pub const SCHEDULE: HealSchedule = HealSchedule { interval: Duration::from_millis(100), slow_refresh: Duration::ZERO };

/// Runs the healing loop of `site` until `done` holds (at most half a minute); the loop is the one the leader runs.
pub async fn heal_until<Check, Done>(site: &SiteNode, what: &str, done: Check)
where
    Check: Fn() -> Done,
    Done: Future<Output = bool>,
{
    let app = site.server.app;
    let ctx = Ctx::background().child();
    let (loop_ctx, canceller, objects) = (ctx.clone(), ctx, site.server.objects());
    let healing = tokio::spawn(async move { app.repl.site_replication_sys.heal_with_leadership(&app.repl, &loop_ctx, objects, SCHEDULE).await });
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut healed = done().await;
    while !healed && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
        healed = done().await;
    }
    canceller.cancel();
    healing.await.unwrap();
    assert!(healed, "not healed in time: {what}");
}

pub async fn has_bucket(site: &SiteNode, bucket: &str) -> bool {
    site.server.objects().get_bucket_info(&Ctx::background(), bucket, BucketOptions::default()).await.is_ok()
}

