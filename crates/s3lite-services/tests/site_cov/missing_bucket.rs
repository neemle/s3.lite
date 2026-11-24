//! The replication configuration of a bucket this site does not have: the steps that read it say so instead of acting.
use crate::fixture::{Linked, linked, system};
use s3lite_services::cmd::{SrStatusInfo, ValidateReplicationDestinationOptions};

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_of_a_bucket_that_is_not_there_is_neither_set_up_nor_healed() {
    let Linked { first, .. } = linked("cov3-missing-bucket").await;
    let (sys, repl) = (system(&first), &first.server.app.repl);

    let set_up = sys.peer_bucket_configure_repl_handler(repl, "no-such-bucket").await;
    assert!(set_up.is_err(), "{set_up:?}");
    let options = ValidateReplicationDestinationOptions::default();
    let healed = sys.heal_bucket_replication_config(&first.server.objects(), "no-such-bucket", &SrStatusInfo::default(), &options).await;
    assert!(healed.is_err(), "{healed:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_without_a_setup_has_no_resync_to_cancel() {
    let alone = s3lite_testkit::site_pair::SiteNode::start("cov3-alone-cancel").await;
    let refused = system(&alone).cancel_resync(&alone.server.app.repl, &alone.server.objects(), s3lite_services::admin_types::PeerInfo::default()).await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_without_object_lock_that_a_peer_asks_to_make_with_the_lock_without_a_creation_time_gets_the_lock_stamped_with_its_own() {
    let node = s3lite_testkit::site_pair::SiteNode::start("cov3-peer-lock-bucket").await;
    system(&node).peer_bucket_make_with_versioning_handler("locked", Default::default()).await.expect("the bucket is made for the peer");
    let options = s3lite_ports::cmd::MakeBucketOptions { lock_enabled: true, ..Default::default() };
    system(&node).peer_bucket_make_with_versioning_handler("locked", options).await.expect("the bucket is made for the peer");
    let (_config, updated_at) = node.server.app.buckets.bucket_metadata_sys.get_object_lock_config("locked").await.expect("the lock configuration of the bucket");
    assert!(!updated_at.is_zero(), "the lock is stamped");
}
