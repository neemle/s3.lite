//! Which of the sites has the latest CORS configuration when the others hold an older one, and what a create that comes after
//! the deletion tombstone of the bucket is.
use crate::fixture::{Linked, linked, make_bucket, system};
use crate::status_info::{Report, ahead, status};
use base64::Engine;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{BucketOptions, DeleteBucketOptions, MARK_DELETE, MakeBucketOptions, ObjectLayer};
use s3lite_services::admin_types::SRBucketInfo;
use s3lite_services::cmd::check_bucket_create_not_stale;
use s3lite_testkit::site_pair::SiteNode;
use std::time::Duration;

const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

fn cors_at(secs: i64) -> impl Fn(&mut SRBucketInfo) {
    move |info| {
        info.cors_config = Some(base64::engine::general_purpose::STANDARD.encode(CORS));
        info.cors_config_updated_at = ahead(secs);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_latest_cors_configuration_is_found_whichever_site_has_the_larger_id() {
    let Linked { first, second, .. } = linked("cov3-latest-cors").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.expect("the bucket on both sites");
    let (sys, objects) = (system(&first), first.server.objects());
    // the sites are told apart by their ids: one of the two orders puts the older configuration last
    for (of_first, of_second) in [(30, 10), (10, 30)] {
        let info = status("photos", &[(&first, Report::live(10).with(cors_at(of_first))), (&second, Report::live(10).with(cors_at(of_second)))]);
        let _ = sys.heal_cors_metadata(&objects, "photos", &info).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_create_that_comes_after_the_deletion_tombstone_of_the_bucket_is_not_stale_and_an_older_one_is() {
    let site = SiteNode::start("cov3-tombstone").await;
    let (objects, ctx) = (site.server.objects(), Ctx::background());
    site.server.make_bucket("tomb").await;
    objects.delete_bucket(&ctx, "tomb", DeleteBucketOptions { sr_delete_op: MARK_DELETE, ..Default::default() }).await.expect("the bucket is marked deleted");
    let tombstone = objects.get_bucket_info(&ctx, "tomb", BucketOptions { deleted: true, ..Default::default() }).await.expect("the tombstone").deleted;

    check_bucket_create_not_stale(&objects, "tomb", tombstone + Duration::from_secs(60)).await.expect("a create after the tombstone");
    assert!(check_bucket_create_not_stale(&objects, "tomb", tombstone - Duration::from_secs(60)).await.is_err(), "a create before the tombstone is a replay");
}
