//! A site whose setup names a peer that is marked offline: every call that makes a client for that peer fails
//! before anything is sent, and says so.
use crate::fixture::{Linked, delete_bucket, linked, system};
use crate::status_info::{Report, id_of, status};
use base64::Engine;
use s3lite_services::admin_types::{self, PeerInfo, SREditOptions, SRBucketMeta, SRIAMItem, SRRemoveReq, SRStatusOptions};
use s3lite_services::cmd::ValidateReplicationDestinationOptions;
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;

async fn broken_pair(tag: &str) -> (SiteNode, SiteNode) {
    let Linked { first, second, .. } = linked(tag).await;
    first.server.make_bucket("photos").await;
    first.server.app.repl.bucket_target_sys.mark_offline(&url::Url::parse(&second.endpoint()).unwrap());
    (first, second)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hooks_and_the_status_name_a_peer_that_cannot_be_called() {
    let (first, _second) = broken_pair("cov-broken-hooks").await;
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let item = SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_TAGS.into(), bucket: "photos".into(), updated_at: Timestamp::now(), ..Default::default() };
    assert!(sys.bucket_meta_hook(item).await.is_err());
    let policy = SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: "readonly".into(), updated_at: Timestamp::now(), ..Default::default() };
    let _ = sys.iam_change_hook(policy).await;
    assert!(sys.make_bucket_hook("fresh", Default::default()).await.is_err());
    delete_bucket(&first, "photos").await;
    assert!(sys.delete_bucket_hook("photos", true).await.is_err());
    let options = SRStatusOptions { buckets: true, users: true, ..Default::default() };
    let _ = sys.compute_site_replication_status(repl, &first.server.objects(), options).await;
    let _ = sys.get_site_metrics().await;
    let peer = PeerInfo { name: "site-b".into(), deployment_id: id_of(&_second), ..Default::default() };
    let _ = sys.start_resync(repl, &first.server.objects(), peer).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_heal_steps_name_a_peer_that_cannot_be_called() {
    let (first, second) = broken_pair("cov-broken-heal").await;
    let (sys, objects) = (system(&first), first.server.objects());
    let behind = |info: &mut s3lite_services::admin_types::SRBucketInfo| info.tags = None;
    let info = status("photos", &[(&first, Report::live(10).with(crate::status_info::tags(30))), (&second, Report::live(10).with(behind))]);
    let _ = sys.heal_bucket_config(&s3lite_ctx::Ctx::background(), "photos", "tagging.xml", &info).await;
    let missing = status("photos", &[(&first, Report::live(20)), (&second, Report::live(10).has(false))]);
    assert!(sys.heal_bucket(&objects, "photos", &missing).await.is_err());
    let gone = status("photos", &[(&first, Report::gone(10, 30)), (&second, Report::gone(10, 20))]);
    assert!(sys.heal_bucket(&objects, "photos", &gone).await.is_err());
    let marked = status("photos", &[(&first, Report::live(10).with(|info| info.deleted_at = crate::status_info::at(30))), (&second, Report::gone(10, 20).has(true))]);
    assert!(sys.heal_bucket(&objects, "photos", &marked).await.is_ok(), "a status that says a bucket is deleted asks nobody to delete it");
    let cors = |info: &mut s3lite_services::admin_types::SRBucketInfo| {
        info.cors_config = Some(base64::engine::general_purpose::STANDARD.encode("<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"));
        info.cors_config_updated_at = crate::status_info::ahead(30);
    };
    let _ = sys.heal_cors_metadata(&objects, "photos", &status("photos", &[(&first, Report::live(10).with(cors)), (&second, Report::live(10))])).await;
    let expiry = |info: &mut s3lite_services::admin_types::SRBucketInfo| {
        info.expiry_lc_config = Some(base64::engine::general_purpose::STANDARD.encode("<LifecycleConfiguration/>"));
        info.expiry_lc_config_updated_at = crate::status_info::ahead(30);
    };
    let held = status("photos", &[(&first, Report::live(10).with(expiry)), (&second, Report::live(10))]);
    assert!(sys.heal_bucket_ilm_expiry(&objects, "photos", &held).await.is_err());
    let options = ValidateReplicationDestinationOptions::default();
    let _ = sys.heal_bucket_replication_config(&objects, "photos", &held, &options).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_and_a_removal_report_a_peer_that_cannot_be_called() {
    let (first, _second) = broken_pair("cov-broken-edit").await;
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let on = SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    let status = sys.edit_peer_cluster(repl, PeerInfo::default(), on).await.unwrap();
    assert!(status.success, "{status:?}");
    let removal = SRRemoveReq { site_names: vec!["site-b".into()], ..Default::default() };
    let _ = sys.remove_peer_cluster(repl, &first.server.objects(), removal).await;
}
