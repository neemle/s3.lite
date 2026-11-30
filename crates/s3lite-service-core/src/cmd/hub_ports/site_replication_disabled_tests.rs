//! What the hub answers while site replication is not configured: the state says the site is off, every change of the
//! peer list is refused with one reason, and the handlers a peer calls keep the change they were given.
use super::*;
use crate::admin_types;
use crate::cmd::{AppState, SrDeps};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// A state of its own: the replication context the refused calls are handed is only read, never written.
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// The reason every refused call answers with.
fn not_configured(error: &anyhow::Error) -> bool {
    error.to_string() == "site replication is not configured"
}

#[tokio::test]
async fn a_deployment_without_site_replication_has_no_site_and_no_name() {
    let sr = DisabledSiteReplication;
    assert!(!sr.is_enabled());
    assert!(sr.site_name().is_empty());
    assert!(sr.deployment_id().is_empty(), "this node belongs to no site, so it has no deployment id to answer with");

    let (peer, found) = sr.get_peer_for_upload("").await;
    assert!(!found, "there is no peer to upload to");
    assert!(peer.endpoint_url.is_none() && peer.deployment_id.is_empty(), "the peer that comes back is empty: there is none");

    let (state, enabled) = sr.state_snapshot();
    assert!(!enabled, "no site state is being kept");
    let _ = state;

    assert!(sr.get_depl_id_for_endpoint("https://site2.example").is_err_and(|error| not_configured(&error)), "an endpoint cannot be matched to a deployment of a site that does not exist");
}

#[tokio::test]
async fn the_cluster_info_and_the_site_diagnostics_are_refused_with_one_reason() {
    let sr = DisabledSiteReplication;
    assert!(sr.get_cluster_info().await.is_err_and(|error| not_configured(&error)));
    assert!(sr.get_site_metrics().await.is_err_and(|error| not_configured(&error)));
    assert!(sr.get_site_client("").await.is_err_and(|error| not_configured(&error)), "there is no client for a site that is not configured");
    assert!(sr.netperf(Duration::from_millis(1)).await.is_err_and(|error| not_configured(&error)), "a network test of the site has no site to test");
}

#[tokio::test]
async fn a_change_of_the_local_iam_or_bucket_is_not_replicated_but_is_accepted() {
    let sr = DisabledSiteReplication;
    assert!(sr.iam_change_hook(admin_types::SRIAMItem::default()).await.is_ok());
    assert!(sr.bucket_meta_hook(admin_types::SRBucketMeta::default()).await.is_ok());
    assert!(sr.make_bucket_hook("bucket", crate::cmd::MakeBucketOptions { lock_enabled: true, force_create: true, ..Default::default() }).await.is_ok(), "making a bucket while the site is off is just making a bucket here");
    assert!(sr.delete_bucket_hook("bucket", true).await.is_ok());
    assert!(sr.heal_iam_deletions(&Ctx::background()).await.is_ok(), "there is nothing to heal for a site that never replicated");
}

#[tokio::test]
async fn editing_the_peers_of_a_site_that_is_not_configured_is_refused() {
    let app = app();
    let sr = DisabledSiteReplication;
    assert!(sr.add_peer_clusters(&app.repl, vec![admin_types::PeerSite::default()], admin_types::SRAddOptions { replicate_ilm_expiry: true, ..Default::default() }).await.is_err_and(|error| not_configured(&error)));
    assert!(sr.edit_peer_cluster(&app.repl, admin_types::PeerInfo { endpoint: "https://site2.example".to_string(), ..Default::default() }, admin_types::SREditOptions { disable_ilm_expiry_replication: true, ..Default::default() }).await.is_err_and(|error| not_configured(&error)));
}

#[tokio::test]
async fn a_peer_that_reports_an_iam_change_is_answered_without_anything_being_changed() {
    let sr = DisabledSiteReplication;
    let updated = Timestamp::from_secs_nanos(1_700_000_000, 0);
    assert!(sr.peer_add_policy_handler("policy", None, updated).await.is_ok());
    assert!(sr.peer_iam_user_change_handler(None, updated).await.is_ok());
    assert!(sr.peer_group_info_change_handler(None, updated).await.is_ok());
    assert!(sr.peer_svc_acc_change_handler(None, updated).await.is_ok());
    assert!(sr.peer_policy_mapping_handler(None, updated).await.is_ok());
    assert!(sr.peer_sts_acc_handler(None, updated).await.is_ok());
}

#[tokio::test]
async fn an_iam_item_a_peer_sends_is_described_but_never_applied() {
    let ctx = Ctx::background();
    let sr = DisabledSiteReplication;
    let (item, outcome) = sr.replication_item(&ctx, admin_types::SRIAMItem { type_: "add-policy".to_string(), name: "policy".to_string(), policy: b"{\"Version\":\"2012-10-17\"}".to_vec(), ..Default::default() }).await;
    assert!(outcome.is_ok(), "describing the item does not fail, there is simply nothing to do with it");
    assert!(item.sriam_item.type_.is_empty() && item.sriam_item.name.is_empty(), "the hub without site replication describes nothing: the item it hands back is empty");
    assert!(item.group_grants.is_empty() && !item.group_snapshot, "nothing was looked up around it");
}

#[tokio::test]
async fn a_peer_call_that_edits_the_site_is_answered_without_touching_anything() {
    let app = app();
    let sr = DisabledSiteReplication;
    assert!(sr.peer_join_req(&app.repl, admin_types::SRPeerJoinReq::default()).await.is_ok());
    assert!(sr.peer_edit_req(admin_types::PeerInfo { deployment_id: "depl-2".to_string(), ..Default::default() }).await.is_ok());
    assert!(sr.peer_state_edit_req(admin_types::SRStateEditReq::default()).await.is_ok());
    assert!(sr.peer_replicate_iam_item(admin_types::SRIAMItem::default()).await.is_ok());
    assert!(sr.peer_replicate_bucket_item(admin_types::SRBucketMeta::default()).await.is_ok());

    let settings = sr.get_idp_settings().await;
    assert!(!settings.ldap.is_ldap_enabled, "a peer asking the identity providers of the site learns that this node has none enabled for the site");
}

#[test]
fn wiring_and_failure_reports_of_a_site_that_is_not_configured_change_nothing() {
    let app = app();
    let sr = DisabledSiteReplication;
    sr.set_deps(SrDeps::of(app));
    sr.log_peer_failure("site2", "listing buckets", anyhow::anyhow!("the peer did not answer"));
    let metrics = sr.iam_revision_metrics();
    assert_eq!(metrics.heal_failures.load(Ordering::SeqCst), 0, "no iam revision was ever healed");
    assert_eq!(metrics.heal_last_success.load(Ordering::SeqCst), 0);
    assert_eq!(metrics.heal_duration_millis.load(Ordering::SeqCst), 0);
}