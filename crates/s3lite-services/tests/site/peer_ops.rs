//! Linking and bucket hooks against peers that differ, fail or are gone.
use crate::fixture::{Linked, delete_bucket, linked, make_bucket, rpc, system, try_add_sites};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{BucketOptions, MakeBucketOptions, ObjectLayer};
use s3lite_services::admin_types::SRAddOptions;
use s3lite_services::cmd::BUCKET_VERSIONING_CONFIG;
use s3lite_sitepb::pb;
use s3lite_testkit::site_pair::{SiteNode, two_sites};
use std::time::Duration;
use tonic::Status;

const SUSPENDED: &[u8] = b"<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";
const ENABLED: &[u8] = b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";

#[tokio::test(flavor = "multi_thread")]
async fn sites_with_different_identity_providers_are_not_linked() {
    let (first, second) = two_sites("ops-idp").await;
    second.server.app.iam.iam_sys.ldap_config().write().ldap.group_search_base_dist_name = "ou=groups,dc=example,dc=com".to_string();
    let error = try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("IAM/IDP settings mismatch between site-a and site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_cannot_tell_its_identity_provider_is_not_linked() {
    let (first, second) = two_sites("ops-idp-fail").await;
    second.faults.fail("idp_settings", Status::internal("no idea"));
    let error = try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to fetch IDP settings from site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_whose_buckets_cannot_be_listed_is_not_linked() {
    let (first, second) = two_sites("ops-s3-fail").await;
    second.faults.fail_s3(true);
    let error = try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to list buckets for site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_does_not_answer_its_identity_is_not_linked() {
    let (first, second) = two_sites("ops-info-fail").await;
    second.faults.fail("info", Status::unavailable("restarting"));
    let error = try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to fetch server info for site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_with_a_bad_endpoint_is_not_linked() {
    let (first, second) = two_sites("ops-bad-endpoint").await;
    let app = first.server.app;
    let mut broken = second.peer_site("site-b");
    broken.endpoint = "not an endpoint".to_string();
    let sites = vec![first.peer_site("site-a"), broken];
    let error = app.repl.site_replication_sys.add_peer_clusters(&app.repl, sites, SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to create site client for site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_failed_with_a_network_error_is_marked_offline_and_reported_empty() {
    let Linked { first, second, .. } = linked("ops-offline").await;
    second.go_down();
    let error = make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("Connection refused"), "{error}");
    second.come_up().await;
    let again = system(&first).make_bucket_hook("photos", MakeBucketOptions::default()).await;
    assert!(again.is_err(), "the target of the peer is offline now: {again:?}");
    let options = s3lite_services::admin_types::SRStatusOptions { buckets: true, ..Default::default() };
    let status = system(&first).site_replication_status(&first.server.app.repl, &first.server.objects(), options).await.unwrap();
    assert!(status.enabled);
}

async fn bucket_with_versioning(second: &SiteNode, versioning: Option<&[u8]>, lock: bool) {
    let ctx = Ctx::background();
    let options = MakeBucketOptions { lock_enabled: lock, ..Default::default() };
    second.server.objects().make_bucket(&ctx, "photos", options).await.unwrap();
    if let Some(document) = versioning {
        second.server.app.buckets.bucket_metadata_sys.update(&ctx, "photos", BUCKET_VERSIONING_CONFIG, document.to_vec()).await.unwrap();
    }
}

async fn make_with_versioning(second: &SiteNode, lock: bool) {
    let request = pb::BucketOpRequest { bucket: "photos".to_string(), operation: "make-with-versioning".to_string(), lock_enabled: lock, versioning_enabled: true, ..Default::default() };
    rpc(second).bucket_op(request).await.unwrap();
}

async fn versioning_state(second: &SiteNode) -> (bool, bool) {
    let (config, _) = second.server.app.buckets.bucket_metadata_sys.get_versioning_config("photos").await.unwrap();
    let config = config.unwrap();
    (config.enabled(), config.suspended())
}

#[tokio::test(flavor = "multi_thread")]
async fn versioning_is_enabled_on_a_bucket_whatever_state_it_was_in() {
    for (document, lock, expected) in [(None, false, "no configuration"), (Some(SUSPENDED), false, "suspended"), (Some(SUSPENDED), true, "suspended with object lock"), (Some(ENABLED), false, "enabled")] {
        let Linked { second, .. } = linked("ops-versioning").await;
        bucket_with_versioning(&second, document, lock).await;
        make_with_versioning(&second, lock).await;
        assert_eq!(versioning_state(&second).await, (true, false), "{expected}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_hook_carries_the_options_of_the_bucket() {
    let Linked { first, second, .. } = linked("ops-options").await;
    let options = MakeBucketOptions { versioning_enabled: true, force_create: true, ..Default::default() };
    first.server.objects().make_bucket(&Ctx::background(), "ghost", options.clone()).await.unwrap();
    system(&first).make_bucket_hook("ghost", options).await.unwrap();
    assert!(second.server.objects().get_bucket_info(&Ctx::background(), "ghost", BucketOptions::default()).await.is_ok());
    let dated = MakeBucketOptions { created_at: s3lite_time::Timestamp::now(), ..Default::default() };
    system(&first).make_bucket_hook("dated", dated).await.unwrap();
    delete_bucket(&first, "ghost").await;
    system(&first).delete_bucket_hook("ghost", true).await.unwrap();
    assert!(second.server.objects().get_bucket_info(&Ctx::background(), "ghost", BucketOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_setup_the_bucket_hooks_do_nothing() {
    let site = SiteNode::start("ops-alone").await;
    system(&site).make_bucket_hook("photos", MakeBucketOptions::default()).await.unwrap();
    system(&site).delete_bucket_hook("photos", false).await.unwrap();
    assert!(system(&site).bucket_meta_hook(Default::default()).await.is_ok());
    let item = s3lite_services::admin_types::SRIAMItem::default();
    system(&site).iam_change_hook(item).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_peer_fails_the_hooks_that_call_it() {
    let Linked { first, second, .. } = linked("ops-hooks").await;
    second.faults.fail("replicate_iam_item", Status::internal("no"));
    second.faults.fail("iam_revisions", Status::internal("no"));
    second.faults.fail("replicate_bucket_meta", Status::internal("no"));
    let user = s3lite_services::admin_types::SRIAMUser { access_key: "alice-key".to_string(), ..Default::default() };
    let item = s3lite_services::admin_types::SRIAMItem { type_: "iam-user".to_string(), iam_user: Some(user), updated_at: s3lite_time::Timestamp::now(), ..Default::default() };
    let error = system(&first).iam_change_hook(item).await;
    assert!(error.is_err(), "{error:?}");
    let meta = s3lite_services::admin_types::SRBucketMeta { type_: "tags".to_string(), bucket: "photos".to_string(), updated_at: s3lite_time::Timestamp::now(), ..Default::default() };
    let error = system(&first).bucket_meta_hook(meta).await.unwrap_err();
    assert!(error.to_string().contains("site-a->site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_peer_still_answers() {
    let Linked { first, second, .. } = linked("ops-slow").await;
    second.faults.delay_all(Duration::from_millis(300));
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    assert!(second.faults.count("bucket_op") >= 2);
    second.faults.heal();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_calls_are_tried_again_after_a_peer_fixed_its_fault() {
    let Linked { first, second, .. } = linked("ops-recover").await;
    second.faults.fail("bucket_op", Status::unavailable("busy"));
    assert!(make_bucket(&first, "photos", MakeBucketOptions::default()).await.is_err());
    second.faults.heal();
    system(&first).make_bucket_hook("photos", MakeBucketOptions::default()).await.unwrap();
    assert!(second.server.objects().get_bucket_info(&Ctx::background(), "photos", BucketOptions::default()).await.is_ok());
}
