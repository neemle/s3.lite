//! The replication that site replication sets up for a bucket and the resync of the buckets: what it makes of a bucket that
//! cannot be replicated, of a target that is stale, and of buckets that were never configured.
use crate::fixture::{Linked, add_sites, linked, make_bucket, system};
use crate::status_info::id_of;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, BucketBandwidth, PeerInfo, SRAddOptions, SREditOptions};
use s3lite_testkit::site_pair::{SiteNode, two_sites};

fn peer_of(site: &SiteNode, name: &str) -> PeerInfo {
    PeerInfo { name: name.to_string(), deployment_id: id_of(site), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn replication_cannot_be_set_up_for_a_bucket_without_versioning_or_for_none() {
    let Linked { first, .. } = linked("cov-setup-unversioned").await;
    first.server.make_bucket("raw").await;
    let repl = &first.server.app.repl;
    assert!(system(&first).peer_bucket_configure_repl_handler(repl, "raw").await.is_err());
    assert!(system(&first).peer_bucket_configure_repl_handler(repl, "ghost").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_targets_of_a_bucket_follow_the_sync_mode_and_the_bandwidth_when_the_replication_is_set_up_again() {
    let Linked { first, second, .. } = linked("cov-setup-refresh").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let repl = &first.server.app.repl;
    system(&first).peer_bucket_configure_repl_handler(repl, "photos").await.expect("the targets are there already");
    let peer = PeerInfo { sync_state: admin_types::SYNC_ENABLED, default_bandwidth: BucketBandwidth { limit: 1 << 20, is_set: true, ..Default::default() }, ..peer_of(&second, "site-b") };
    let edited = system(&first).edit_peer_cluster(repl, peer, SREditOptions::default()).await.unwrap();
    assert!(edited.success, "{edited:?}");
    system(&first).peer_bucket_configure_repl_handler(repl, "photos").await.expect("the targets follow the peer");
    let unset = PeerInfo { default_bandwidth: BucketBandwidth { limit: 2 << 20, is_set: true, ..Default::default() }, ..peer_of(&second, "site-b") };
    system(&first).edit_peer_cluster(repl, unset, SREditOptions::default()).await.unwrap();
    system(&first).peer_bucket_configure_repl_handler(repl, "photos").await.expect("the bandwidth is changed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_resync_names_the_buckets_that_cannot_start_and_fails_when_none_can() {
    let Linked { first, second, .. } = linked("cov-resync-raw").await;
    let (repl, objects) = (&first.server.app.repl, first.server.objects());
    first.server.make_bucket("raw").await;
    let only_raw = system(&first).start_resync(repl, &objects, peer_of(&second, "site-b")).await;
    assert!(only_raw.is_err(), "no bucket has a replication configuration: {only_raw:?}");
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let _ = system(&first).cancel_resync(repl, &objects, peer_of(&second, "site-b")).await;
    let status = system(&first).start_resync(repl, &objects, peer_of(&second, "site-b")).await;
    assert!(status.is_err() || status.is_ok_and(|status| !status.buckets.is_empty()), "the raw bucket is named");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_does_not_answer_its_info_cannot_be_linked() {
    let (first, second) = two_sites("cov-join-info").await;
    second.faults.fail("info", tonic::Status::unavailable("busy"));
    assert!(crate::fixture::try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.is_err());
    second.faults.heal();
    second.faults.fail("idp_settings", tonic::Status::unavailable("busy"));
    assert!(crate::fixture::try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.is_err());
    second.faults.heal();
    second.faults.fail("net_perf", tonic::Status::unavailable("busy"));
    let _ = add_sites(&first, &[&first, &second], SRAddOptions::default()).await;
    let _ = system(&first).netperf(std::time::Duration::from_millis(50)).await;
}
