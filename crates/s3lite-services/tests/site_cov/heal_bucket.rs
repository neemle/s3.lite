//! The healing of a bucket on a status that is built by hand: which site makes, purges or marks the bucket, and what a
//! peer that refuses at the first or at the second call makes of it.
use crate::fixture::{Linked, linked, lose_write_quorum, system};
use crate::status_info::{Report, status};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{BucketOptions, ObjectLayer};
use s3lite_services::cmd::ValidateReplicationDestinationOptions;
use s3lite_testkit::site_pair::{SiteNode, two_sites};
use tonic::Status;

async fn exists(site: &SiteNode, bucket: &str) -> bool {
    site.server.objects().get_bucket_info(&Ctx::background(), bucket, BucketOptions::default()).await.is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_without_a_setup_has_nothing_to_heal() {
    let (site, other) = two_sites("cov-unlinked").await;
    let info = status("photos", &[(&site, Report::live(10)), (&other, Report::live(10))]);
    let objects = site.server.objects();
    let sys = system(&site);
    assert!(sys.heal_bucket(&objects, "photos", &info).await.is_ok());
    assert!(sys.heal_cors_metadata(&objects, "photos", &info).await.is_ok());
    assert!(sys.heal_ilm_expiry_config(&objects, &info).await.is_ok());
    assert!(sys.heal_bucket_ilm_expiry(&objects, "photos", &info).await.is_ok());
    let options = ValidateReplicationDestinationOptions::default();
    assert!(sys.heal_bucket_replication_config(&objects, "photos", &info, &options).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_a_peer_changed_last_is_left_to_that_peer() {
    let Linked { first, second, .. } = linked("cov-heal-peer-latest").await;
    let info = status("photos", &[(&first, Report::live(10)), (&second, Report::live(20))]);
    assert!(system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.is_ok());
    assert!(!exists(&first, "photos").await && !exists(&second, "photos").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_a_peer_misses_is_made_there_by_the_site_that_changed_it_last() {
    let Linked { first, second, .. } = linked("cov-heal-make").await;
    first.server.make_bucket_with("photos", s3lite_ports::cmd::MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await;
    let info = status("photos", &[(&first, Report::live(20)), (&second, Report::live(10).has(false))]);
    system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.expect("made on the peer, the replication is configured");
    assert!(exists(&second, "photos").await, "made on the peer");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_the_first_or_the_second_call_of_the_creation_is_named() {
    let Linked { first, second, .. } = linked("cov-heal-make-refused").await;
    let info = status("photos", &[(&first, Report::live(20)), (&second, Report::live(10).has(false))]);
    second.faults.fail("bucket_op", Status::unavailable("busy"));
    let error = system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.unwrap_err();
    assert!(error.to_string().contains("site-a->site-b"), "{error}");
    second.faults.heal();
    second.faults.fail_after("bucket_op", 1, Status::unavailable("busy"));
    let error = system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.unwrap_err();
    assert!(error.to_string().contains("site-a->site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_cannot_write_cannot_make_the_missing_bucket_locally() {
    let Linked { first, second, .. } = linked("cov-heal-make-local").await;
    let info = status("photos", &[(&first, Report::live(20).has(false)), (&second, Report::live(10))]);
    lose_write_quorum(&first);
    let error = system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.unwrap_err();
    assert!(error.to_string().contains("error healing bucket"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_bucket_is_purged_once_no_site_has_it_and_a_refusing_peer_keeps_its_marker() {
    let Linked { first, second, .. } = linked("cov-heal-purge").await;
    let info = status("photos", &[(&first, Report::gone(10, 30)), (&second, Report::gone(10, 20))]);
    system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.expect("purged");
    second.faults.fail("bucket_op", Status::unavailable("busy"));
    let error = system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.unwrap_err();
    assert!(error.to_string().contains("site-a->site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_bucket_that_some_site_still_has_is_marked_deleted_there() {
    let Linked { first, second, .. } = linked("cov-heal-mark").await;
    first.server.make_bucket("photos").await;
    let info = status("photos", &[(&first, Report::live(10).with(|info| info.deleted_at = crate::status_info::at(30))), (&second, Report::gone(10, 20).has(true))]);
    second.faults.fail("bucket_op", Status::unavailable("busy"));
    let error = system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.unwrap_err();
    assert!(error.to_string().contains("site-a->site-b"), "{error}");
    second.faults.heal();
    system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.expect("marked deleted on both sites");
    assert!(!exists(&first, "photos").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_every_site_has_and_marks_deleted_is_left_alone() {
    let Linked { first, second, .. } = linked("cov-heal-noop").await;
    let info = status("photos", &[(&first, Report::gone(10, 30).has(true)), (&second, Report::gone(10, 20).has(true))]);
    assert!(system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_bucket_deletion_that_the_object_layer_refuses_is_named() {
    let Linked { first, second, .. } = linked("cov-heal-mark-local").await;
    first.server.make_bucket("photos").await;
    lose_write_quorum(&first);
    let info = status("photos", &[(&first, Report::live(10).with(|info| info.deleted_at = crate::status_info::at(30))), (&second, Report::gone(10, 20).has(true))]);
    let error = system(&first).heal_bucket(&first.server.objects(), "photos", &info).await.unwrap_err();
    assert!(error.to_string().contains("error healing bucket"), "the drives of the site refuse the deletion: {error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_this_site_misses_is_made_here_and_the_replication_that_needs_the_bucket_of_the_peer_fails_without_it() {
    let Linked { first, second, .. } = linked("cov3-heal-local-missing").await;
    let info = status("photos", &[(&first, Report::live(10).has(false)), (&second, Report::live(20))]);
    let healed = system(&first).heal_bucket(&first.server.objects(), "photos", &info).await;
    assert!(healed.is_err(), "the peer has no bucket to replicate to: {healed:?}");
    assert!(first.server.objects().get_bucket_info(&s3lite_ctx::Ctx::background(), "photos", Default::default()).await.is_ok(), "the bucket is made here first");
}
