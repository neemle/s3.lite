//! Changing the setup: editing a peer, removing sites, and what the peers do with such requests.
use crate::fixture::{Linked, add_sites, linked, make_bucket, rpc, system};
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, BucketBandwidth, PeerInfo, SREditOptions, SRRemoveReq, SRAddOptions};
use s3lite_sitepb::pb;
use s3lite_testkit::site_pair::SiteNode;

fn peer_of(site: &SiteNode, name: &str) -> PeerInfo {
    PeerInfo { name: name.to_string(), deployment_id: site.server.app.rt.deployment_id(), ..Default::default() }
}

async fn edit(from: &SiteNode, peer: PeerInfo, options: SREditOptions) -> anyhow::Result<admin_types::ReplicateEditStatus> {
    system(from).edit_peer_cluster(&from.server.app.repl, peer, options).await
}

async fn remove(from: &SiteNode, request: SRRemoveReq) -> anyhow::Result<admin_types::ReplicateRemoveStatus> {
    system(from).remove_peer_cluster(&from.server.app.repl, &from.server.objects(), request).await
}

async fn three_sites(tag: &str) -> (SiteNode, SiteNode, SiteNode) {
    let (first, second) = s3lite_testkit::site_pair::two_sites(tag).await;
    let third = SiteNode::start(&format!("{tag}-c")).await;
    add_sites(&first, &[&first, &second, &third], SRAddOptions::default()).await;
    (first, second, third)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sync_mode_and_the_bandwidth_of_a_peer_are_edited_on_all_sites() {
    let Linked { first, second, .. } = linked("edit-sync").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let peer = PeerInfo {
        sync_state: admin_types::SYNC_ENABLED,
        default_bandwidth: BucketBandwidth { limit: 1 << 20, is_set: true, ..Default::default() },
        ..peer_of(&second, "site-b")
    };
    let status = edit(&first, peer, SREditOptions::default()).await.unwrap();
    assert!(status.success, "{status:?}");
    let on_first = system(&first).get_cluster_info().await.unwrap();
    let edited = on_first.sites.iter().find(|site| site.name == "site-b").unwrap();
    assert_eq!((edited.sync_state.as_str(), edited.default_bandwidth.limit), ("enable", 1 << 20));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_peer_cannot_be_edited() {
    let Linked { first, .. } = linked("edit-unknown").await;
    let unknown = PeerInfo { deployment_id: "no-such-deployment".to_string(), name: "ghost".to_string(), endpoint: "http://127.0.0.1:1".to_string(), ..Default::default() };
    let error = edit(&first, unknown, SREditOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("not found in existing replicated sites"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_endpoint_of_a_peer_is_changed_when_it_still_belongs_to_the_peer() {
    let Linked { first, second, .. } = linked("edit-endpoint").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let same = PeerInfo { endpoint: second.endpoint(), ..peer_of(&second, "site-b") };
    let refused = edit(&first, same, SREditOptions::default()).await.unwrap_err();
    assert!(refused.to_string().contains("already configured in site replication"), "{refused}");
    let moved = PeerInfo { endpoint: second.endpoint().replace("127.0.0.1", "localhost"), ..peer_of(&second, "site-b") };
    let status = edit(&first, moved.clone(), SREditOptions::default()).await.unwrap();
    assert!(status.success, "{status:?}");
    let info = system(&first).get_cluster_info().await.unwrap();
    assert_eq!(info.sites.iter().find(|site| site.name == "site-b").unwrap().endpoint, moved.endpoint);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_endpoint_of_another_site_or_of_nothing_is_refused() {
    let Linked { first, second, .. } = linked("edit-wrong").await;
    let foreign = PeerInfo { endpoint: first.endpoint(), ..peer_of(&second, "site-b") };
    let error = edit(&first, foreign, SREditOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("does not belong to deployment expected"), "{error}");
    let other = SiteNode::start("edit-wrong-c").await;
    let unknown_account = PeerInfo { endpoint: other.endpoint(), ..peer_of(&second, "site-b") };
    let error = edit(&first, unknown_account, SREditOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("not reachable"), "{error}");
    let gone = SiteNode::start("edit-wrong-d").await;
    let address = gone.endpoint();
    drop(gone);
    let unreachable = PeerInfo { endpoint: address, ..peer_of(&second, "site-b") };
    let error = edit(&first, unreachable, SREditOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("not reachable"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_local_site_cannot_get_a_sync_mode_or_a_bandwidth_limit() {
    let Linked { first, .. } = linked("edit-self").await;
    let sync = PeerInfo { sync_state: admin_types::SYNC_ENABLED, ..peer_of(&first, "site-a") };
    let error = edit(&first, sync, SREditOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("a peer cluster, rather than the local cluster"), "{error}");
    let limited = PeerInfo { default_bandwidth: BucketBandwidth { limit: 5, is_set: true, ..Default::default() }, ..peer_of(&first, "site-a") };
    let error = edit(&first, limited, SREditOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("invalid deployment id specified"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_of_expiry_rules_is_switched_on_and_off_for_all_sites() {
    let Linked { first, second, .. } = linked("edit-ilm").await;
    let on = SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    assert!(edit(&first, PeerInfo::default(), on.clone()).await.unwrap().success);
    for site in [&first, &second] {
        assert!(system(site).get_cluster_info().await.unwrap().sites.iter().all(|peer| peer.replicate_ilm_expiry));
    }
    let again = edit(&first, PeerInfo::default(), on).await.unwrap();
    assert!(again.err_detail.contains("ILM expiry already set to true"), "{again:?}");
    let off = SREditOptions { disable_ilm_expiry_replication: true, ..Default::default() };
    assert!(edit(&first, PeerInfo::default(), off).await.unwrap().success);
    assert!(system(&second).get_cluster_info().await.unwrap().sites.iter().all(|peer| !peer.replicate_ilm_expiry));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_is_down_during_an_edit_is_reported_as_partially_failed() {
    let Linked { first, second, .. } = linked("edit-down").await;
    second.go_down();
    let on = SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    let status = edit(&first, PeerInfo::default(), on).await.unwrap();
    assert!(status.status.contains("partially failed"), "{status:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_without_a_setup_is_refused() {
    let site = SiteNode::start("edit-alone").await;
    let error = edit(&site, PeerInfo::default(), SREditOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("not enabled"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_site_leaves_the_others_linked() {
    let (first, second, third) = three_sites("remove-one").await;
    let status = remove(&first, SRRemoveReq { site_names: vec!["site-c".to_string()], ..Default::default() }).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_SUCCESS);
    assert_eq!(system(&first).get_cluster_info().await.unwrap().sites.len(), 2);
    assert_eq!(system(&second).get_cluster_info().await.unwrap().sites.len(), 2);
    assert!(!system(&third).is_enabled());
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_one_of_two_sites_ends_the_setup_on_both() {
    let Linked { first, second, .. } = linked("remove-two").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let status = remove(&first, SRRemoveReq { site_names: vec!["site-b".to_string()], ..Default::default() }).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_SUCCESS);
    assert!(!system(&first).is_enabled() && !system(&second).is_enabled());
    let config = first.server.app.buckets.bucket_metadata_sys.get_replication_config(&s3lite_ctx::Ctx::background(), "photos").await;
    assert!(config.is_err(), "the replication rules of the bucket are gone");
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_all_sites_clears_every_site() {
    let (first, second, third) = three_sites("remove-all").await;
    let status = remove(&first, SRRemoveReq { remove_all: true, ..Default::default() }).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_SUCCESS);
    for site in [&first, &second, &third] {
        assert!(!system(site).is_enabled());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_an_unknown_site_or_without_a_setup_is_refused() {
    let Linked { first, .. } = linked("remove-unknown").await;
    let error = remove(&first, SRRemoveReq { site_names: vec!["ghost".to_string()], ..Default::default() }).await.unwrap_err();
    assert!(error.to_string().contains("unable to find site replication configuration"), "{error}");
    let alone = SiteNode::start("remove-alone").await;
    let error = remove(&alone, SRRemoveReq { remove_all: true, ..Default::default() }).await.unwrap_err();
    assert!(error.to_string().contains("not enabled"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_fails_the_removal_gives_a_partial_status() {
    let (first, _second, third) = three_sites("remove-partial").await;
    third.faults.fail("remove_peer", tonic::Status::internal("disk on fire"));
    let status = remove(&first, SRRemoveReq { remove_all: true, ..Default::default() }).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_PARTIAL);
    assert!(status.err_detail.contains("unable to update peer"), "{status:?}");
    assert!(!system(&first).is_enabled());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_failure_keeps_the_setup_when_not_all_sites_are_removed() {
    let (first, second, _third) = three_sites("remove-keep").await;
    second.faults.fail("remove_peer", tonic::Status::internal("disk on fire"));
    let status = remove(&first, SRRemoveReq { site_names: vec!["site-c".to_string()], ..Default::default() }).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_PARTIAL);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_checks_who_asks_it_to_unlink_sites() {
    let Linked { second, .. } = linked("unlink-requestor").await;
    let stranger = pb::RemoveRequest { requesting_deployment_id: "somebody-else".to_string(), site_names: vec!["site-a".to_string()], remove_all: false };
    let error = rpc(&second).remove_peer(stranger).await.unwrap_err();
    assert!(error.message().contains("requesting site not found"), "{error:?}");
    let nothing = pb::RemoveRequest { site_names: vec!["ghost".to_string()], ..Default::default() };
    assert!(rpc(&second).remove_peer(nothing).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_applies_an_edit_of_the_state_only_when_it_is_newer() {
    let Linked { first, second, .. } = linked("state-edit").await;
    let info = system(&first).get_cluster_info().await.unwrap();
    let mut peers: std::collections::HashMap<String, pb::PeerInfo> = std::collections::HashMap::new();
    for site in &info.sites {
        peers.insert(site.deployment_id.clone(), pb::PeerInfo { name: site.name.clone(), deployment_id: site.deployment_id.clone(), endpoint: site.endpoint.clone(), replicate_ilm_expiry: true, ..Default::default() });
    }
    let old = pb::StateRequest { peers: peers.clone(), updated_at: Some(pb::Time { seconds: 1, nanos: 0 }) };
    rpc(&second).edit_state(old).await.unwrap();
    assert!(system(&second).get_cluster_info().await.unwrap().sites.iter().all(|peer| !peer.replicate_ilm_expiry));
    let fresh = pb::StateRequest { peers, updated_at: Some(pb::Time { seconds: 4_000_000_000, nanos: 0 }) };
    rpc(&second).edit_state(fresh).await.unwrap();
    assert!(system(&second).get_cluster_info().await.unwrap().sites.iter().all(|peer| peer.replicate_ilm_expiry));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_refuses_to_join_a_setup_that_does_not_name_it() {
    let Linked { second, .. } = linked("join-wrong").await;
    let foreign = pb::JoinRequest { svc_acct_access_key: "site-replicator-0".to_string(), svc_acct_secret_key: "secret-secret".to_string(), ..Default::default() };
    let error = rpc(&second).join(foreign).await.unwrap_err();
    assert!(error.message().contains("none of the given sites correspond to the current one"), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_goes_to_the_site_that_handles_it() {
    let alone = SiteNode::start("upload-alone").await;
    let (peer, local) = system(&alone).get_peer_for_upload("anything").await;
    assert!(local && peer.deployment_id.is_empty());
    let Linked { first, second, .. } = linked("upload-peer").await;
    let (own, local) = system(&first).get_peer_for_upload(&first.server.app.rt.deployment_id()).await;
    assert!(local && own.name == "site-a");
    let (other, local) = system(&first).get_peer_for_upload(&second.server.app.rt.deployment_id()).await;
    assert!(!local && other.name == "site-b");
    assert_eq!(other.endpoint_url.map(|url| url.to_string()), Some(format!("{}/", second.endpoint())));
    let (unknown, local) = system(&first).get_peer_for_upload("no-such-deployment").await;
    assert!(local && unknown.name.is_empty());
}
