//! The replication targets of a bucket that are stale (their bandwidth and sync mode are not those of the peer) or that lead to
//! another bucket of the peer or to the peer over another scheme: what the setup of the replication and the move of an endpoint
//! make of them.
use crate::fixture::{Linked, linked, make_bucket, system};
use crate::status_info::id_of;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, BucketBandwidth, PeerInfo, SREditOptions};
use s3lite_services::cmd::*;
use s3lite_testkit::site_pair::SiteNode;

fn peer_of(site: &SiteNode, name: &str) -> PeerInfo {
    PeerInfo { name: name.to_string(), deployment_id: id_of(site), endpoint: site.endpoint(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_is_stale_is_refreshed_and_one_that_cannot_be_refreshed_fails_the_setup() {
    let Linked { first, second, .. } = linked("cov-gap2-stale").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let (sys, repl, ctx) = (system(&first), &first.server.app.repl, Ctx::background());
    let peer = PeerInfo { sync_state: admin_types::SYNC_ENABLED, default_bandwidth: BucketBandwidth { limit: 1 << 20, is_set: true, ..Default::default() }, ..peer_of(&second, "site-b") };
    assert!(sys.edit_peer_cluster(repl, peer, SREditOptions::default()).await.unwrap().success);

    // the bandwidth of the target is lost: the setup sets it again, with the sync mode of the peer
    let mut target = repl.bucket_target_sys.list_bucket_targets(&ctx, "photos").unwrap().targets[0].clone();
    target.bandwidth_limit = 0;
    repl.bucket_target_sys.set_target(&ctx, "photos", &target, true).await.unwrap();
    sys.peer_bucket_configure_repl_handler(repl, "photos").await.expect("the target is refreshed");

    // the peer is down: the target cannot be refreshed
    target.bandwidth_limit = 0;
    repl.bucket_target_sys.set_target(&ctx, "photos", &target, true).await.unwrap();
    second.go_down();
    let refused = sys.peer_bucket_configure_repl_handler(repl, "photos").await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_targets_that_lead_to_another_bucket_or_over_another_scheme_stay_where_they_are_when_the_peer_moves() {
    let Linked { first, second, .. } = linked("cov-gap2-elsewhere").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let ctx = Ctx::background();
    second.server.objects().make_bucket(&ctx, "elsewhere", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let mut other = repl.bucket_target_sys.list_bucket_targets(&ctx, "photos").unwrap().targets[0].clone();
    other.target_bucket = "elsewhere".to_string();
    other.arn = String::new();
    (other.arn, _) = repl.bucket_target_sys.get_remote_arn("photos", Some(&other), &id_of(&second));
    repl.bucket_target_sys.set_target(&ctx, "photos", &other, false).await.expect("a target to another bucket of the peer");

    let previous = peer_of(&second, "site-b");
    let moved = PeerInfo { endpoint: "http://127.0.0.1:1".into(), ..previous.clone() };
    sys.update_target_endpoints(repl, &previous, &moved).await.expect("the targets that cannot be moved are logged");
    let secure = PeerInfo { endpoint: previous.endpoint.replacen("http://", "https://", 1), ..previous.clone() };
    sys.update_target_endpoints(repl, &secure, &moved).await.expect("no target leads there over https");
}
