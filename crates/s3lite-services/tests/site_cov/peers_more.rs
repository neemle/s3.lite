//! The handlers of a site that the happy paths leave out: a bucket that is adopted with a lock, a site that lost the
//! account it calls its peers with, an edit that names the site itself or an endpoint that is no URL, a removal of a site
//! the peer does not know, and a sync of buckets that have no configuration.
use crate::fixture::{Linked, linked, make_bucket, system};
use crate::status_info::id_of;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, BucketBandwidth, PeerInfo, SRAddOptions, SREditOptions, SRIAMItem, SRRemoveReq, SRStatusOptions};
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;

fn peer_of(site: &SiteNode, name: &str) -> PeerInfo {
    PeerInfo { name: name.to_string(), deployment_id: id_of(site), endpoint: site.endpoint(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_exists_without_a_lock_is_adopted_with_one_and_a_site_that_is_not_linked_refuses_a_delete() {
    let Linked { first, .. } = linked("cov-more-adopt").await;
    first.server.make_bucket("plain").await;
    let sys = system(&first);
    let options = MakeBucketOptions { versioning_enabled: true, lock_enabled: true, created_at: Timestamp::now(), ..Default::default() };
    sys.peer_bucket_make_with_versioning_handler("plain", options.clone()).await.expect("the bucket is adopted");
    sys.peer_bucket_make_with_versioning_handler("plain", options).await.expect("and again, with its lock");
    let alone = SiteNode::start("cov-more-alone").await;
    assert!(system(&alone).peer_bucket_delete_handler("plain", Default::default()).await.is_err(), "site replication is not enabled");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_without_its_replicator_account_cannot_call_its_peers() {
    let Linked { first, second, .. } = linked("cov-more-no-account").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let ctx = Ctx::background();
    first.server.app.iam.iam_sys.delete_service_account(&ctx, "site-replicator-0", true).await.expect("the account is deleted");
    let (sys, repl, objects) = (system(&first), &first.server.app.repl, first.server.objects());
    assert!(sys.peer_bucket_configure_repl_handler(repl, "photos").await.is_err());
    let item = SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: "readonly".into(), updated_at: Timestamp::now(), ..Default::default() };
    let _ = sys.iam_change_hook(item).await;
    let options = SRStatusOptions { buckets: true, policies: true, users: true, groups: true, metrics: true, ..Default::default() };
    let _ = sys.site_replication_meta_info(repl, &objects, options.clone()).await;
    let _ = sys.compute_site_replication_status(repl, &objects, options).await;
    let _ = sys.start_resync(repl, &objects, peer_of(&second, "site-b")).await;
    let _ = sys.make_bucket_hook("fresh", Default::default()).await;
    let _ = sys.sync_to_all_peers(repl, SRAddOptions::default()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_that_names_this_site_or_an_endpoint_that_is_no_url_is_refused() {
    let Linked { first, second, .. } = linked("cov-more-edit").await;
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let bandwidth = BucketBandwidth { limit: 1 << 20, is_set: true, ..Default::default() };
    let own = PeerInfo { sync_state: admin_types::SYNC_ENABLED, default_bandwidth: bandwidth.clone(), ..peer_of(&first, "site-a") };
    assert!(sys.edit_peer_cluster(repl, own.clone(), SREditOptions::default()).await.is_err(), "no bandwidth is held back from this site itself");
    let own_sync = PeerInfo { default_bandwidth: BucketBandwidth::default(), ..own };
    assert!(sys.edit_peer_cluster(repl, own_sync, SREditOptions::default()).await.is_err(), "no sync mode for this site itself");
    let same_endpoint = PeerInfo { default_bandwidth: bandwidth, ..peer_of(&second, "site-b") };
    let edited = sys.edit_peer_cluster(repl, same_endpoint, SREditOptions::default()).await.unwrap();
    assert!(edited.success, "{edited:?}");
    let same_again = peer_of(&second, "site-b");
    assert!(sys.edit_peer_cluster(repl, same_again, SREditOptions::default()).await.is_err(), "the endpoint is the one that is configured");
    let no_url = PeerInfo { endpoint: "::not a url::".into(), ..peer_of(&second, "site-b") };
    assert!(sys.edit_peer_cluster(repl, no_url, SREditOptions::default()).await.is_err());
    let nowhere = PeerInfo { endpoint: "http://127.0.0.1:1".into(), ..peer_of(&second, "site-b") };
    assert!(sys.edit_peer_cluster(repl, nowhere, SREditOptions::default()).await.is_err(), "the endpoint does not answer");
    let ghost = PeerInfo { name: "ghost".into(), deployment_id: "no-such-deployment".into(), endpoint: second.endpoint(), ..Default::default() };
    assert!(sys.edit_peer_cluster(repl, ghost, SREditOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_targets_of_the_buckets_follow_an_endpoint_that_does_not_answer_or_that_no_bucket_uses() {
    let Linked { first, second, .. } = linked("cov-more-targets").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    first.server.make_bucket("raw").await;
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let previous = peer_of(&second, "site-b");
    let moved = PeerInfo { endpoint: "http://127.0.0.1:1".into(), default_bandwidth: BucketBandwidth { limit: 1 << 20, is_set: true, ..Default::default() }, sync_state: admin_types::SYNC_ENABLED, ..previous.clone() };
    sys.update_target_endpoints(repl, &previous, &moved).await.expect("the targets that cannot be moved are logged");
    let elsewhere = PeerInfo { endpoint: "https://127.0.0.2:9".into(), ..previous.clone() };
    sys.update_target_endpoints(repl, &elsewhere, &previous).await.expect("no target leads there");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_a_peer_does_not_know_is_a_failure_of_that_peer_to_remove_it() {
    let Linked { first, second, .. } = linked("cov-more-unlink").await;
    let (sys_first, sys_second) = (system(&first), system(&second));
    let mut state = sys_second.clone_state();
    state.peers.retain(|_, peer| peer.name != "site-b");
    sys_second.save_to_disk(state).await.expect("the peer forgot site-b");
    let removal = SRRemoveReq { site_names: vec!["site-b".into()], ..Default::default() };
    let status = sys_first.remove_peer_cluster(&first.server.app.repl, &first.server.objects(), removal).await.expect("the peer that does not know the site is named");
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_PARTIAL, "{}", status.err_detail);
}

#[tokio::test(flavor = "multi_thread")]
async fn buckets_without_configuration_are_synced_with_and_without_the_expiry_rules() {
    let Linked { first, second: _second, .. } = linked("cov-more-sync").await;
    first.server.make_bucket("plain").await;
    let (sys, repl) = (system(&first), &first.server.app.repl);
    sys.sync_to_all_peers(repl, SRAddOptions::default()).await.expect("a bucket with nothing to replicate");
    sys.sync_to_all_peers(repl, SRAddOptions { replicate_ilm_expiry: true }).await.expect("and with the expiry rules");
}
