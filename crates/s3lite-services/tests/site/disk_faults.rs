//! A site that cannot write its state: what its peers and its own requests answer.
use crate::fixture::{Linked, STATUS_PARTIAL, add_sites, linked, lose_write_quorum, make_bucket, rpc, system, try_add_sites};
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, PeerInfo, SREditOptions, SRAddOptions, SRRemoveReq};
use s3lite_sitepb::pb;
use s3lite_testkit::site_pair::{SiteNode, two_sites};

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_cannot_write_refuses_to_join() {
    let (first, second) = two_sites("disk-join").await;
    lose_write_quorum(&second);
    let error = try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to link with peer site-b"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_cannot_write_cannot_make_the_service_account_of_the_setup() {
    let (first, second) = two_sites("disk-account").await;
    lose_write_quorum(&first);
    let error = try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to create local service account"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_cannot_save_its_state_after_the_peers_joined_reports_a_partial_link() {
    let Linked { first, second, .. } = linked("disk-link").await;
    let third = SiteNode::start("disk-link-c").await;
    lose_write_quorum(&first);
    let status = add_sites(&first, &[&first, &second, &third], SRAddOptions::default()).await;
    assert_eq!(status.status, STATUS_PARTIAL);
    assert!(status.err_detail.contains("unable to save cluster-replication state on local"), "{status:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_that_cannot_be_saved_locally_is_a_partial_edit() {
    let Linked { first, second: _second, .. } = linked("disk-edit").await;
    lose_write_quorum(&first);
    let on = SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    let status = system(&first).edit_peer_cluster(&first.server.app.repl, PeerInfo::default(), on).await.unwrap();
    assert!(status.err_detail.contains("unable to save cluster-replication state on local"), "{status:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_that_cannot_be_saved_is_an_error() {
    let Linked { first, second: _second, .. } = linked("disk-remove").await;
    lose_write_quorum(&first);
    let request = SRRemoveReq { site_names: vec!["site-b".to_string()], ..Default::default() };
    let result = system(&first).remove_peer_cluster(&first.server.app.repl, &first.server.objects(), request).await;
    assert!(result.is_err(), "{result:?}");
    let all = SRRemoveReq { remove_all: true, ..Default::default() };
    let status = system(&first).remove_peer_cluster(&first.server.app.repl, &first.server.objects(), all).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_PARTIAL);
    assert!(status.err_detail.contains("site replication is not enabled"), "the peer was unlinked by the first attempt: {status:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_cannot_write_refuses_the_changes_of_the_setup() {
    let Linked { first, second, .. } = linked("disk-peer").await;
    lose_write_quorum(&second);
    let edit = pb::PeerInfo { deployment_id: first.server.app.rt.deployment_id(), endpoint: first.endpoint(), ..Default::default() };
    assert!(rpc(&second).edit_peer(edit).await.is_err());
    let newer = pb::StateRequest { peers: Default::default(), updated_at: Some(pb::Time { seconds: 4_000_000_000, nanos: 0 }) };
    assert!(rpc(&second).edit_state(newer).await.is_err());
    let unlink = pb::RemoveRequest { requesting_deployment_id: first.server.app.rt.deployment_id(), site_names: vec!["site-a".to_string()], remove_all: false };
    assert!(rpc(&second).remove_peer(unlink).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_cannot_be_made_on_a_site_that_cannot_write() {
    let Linked { first, second, .. } = linked("disk-bucket").await;
    lose_write_quorum(&second);
    let error = make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("site-a->site-b"), "{error}");
}
