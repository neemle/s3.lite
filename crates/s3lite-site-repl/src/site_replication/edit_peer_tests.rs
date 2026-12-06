//! The edit of a setup: a site asked to change a peer (endpoint, sync mode, bandwidth, expiry rule replication), and a peer
//! told about a change.
use super::world_tests::peer::{Call, PeerState};
use super::world_tests::*;
use crate::{BUCKET_TARGETS_FILE, admin_types};
use s3lite_time::Timestamp;

fn edit_of(peer_id: &str, endpoint: &str) -> admin_types::PeerInfo {
    admin_types::PeerInfo { deployment_id: peer_id.into(), endpoint: endpoint.into(), name: "Dublin".into(), ..Default::default() }
}

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

async fn edit(world: &World, peer: admin_types::PeerInfo, options: admin_types::SREditOptions) -> crate::prelude::Result<admin_types::ReplicateEditStatus> {
    world.site.edit_peer_cluster(repl_of(world), peer, options).await
}

fn endpoint_of(world: &World, deployment_id: &str) -> String {
    world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == deployment_id).unwrap().endpoint
}

fn edits_received(peer: &PeerState) -> Vec<s3lite_sitepb::pb::PeerInfo> {
    peer.calls().into_iter().filter_map(|call| if let Call::Edit(info) = call { Some(info) } else { None }).collect()
}

fn host_of(endpoint: &str) -> String {
    endpoint.trim_start_matches("http://").to_string()
}

fn target_to(bucket: &str, host: &str) -> admin_types::BucketTarget {
    admin_types::BucketTarget { source_bucket: bucket.into(), target_bucket: bucket.into(), endpoint: host.into(), secure: false, type_: admin_types::REPLICATION_SERVICE, arn: format!("arn:s3lite:replication::west:{bucket}"), deployment_id: "west".into(), ..Default::default() }
}

#[tokio::test]
async fn an_edit_is_refused_when_there_is_no_setup_or_the_peer_is_not_in_it() {
    let world = World::new().await;
    assert!(edit(&world, edit_of("west", "http://127.0.0.1:1"), Default::default()).await.is_err(), "no setup");

    let (world, _peer) = world_with_peer().await;
    let error = edit(&world, edit_of("nowhere", "http://127.0.0.1:1"), Default::default()).await.unwrap_err();
    assert!(error.to_string().contains("nowhere not found in existing replicated sites"), "{error}");
    let sync_on_self = admin_types::PeerInfo { sync_state: admin_types::SYNC_ENABLED, ..edit_of(LOCAL_ID, "") };
    let error = edit(&world, sync_on_self, Default::default()).await.unwrap_err();
    assert!(error.to_string().contains("a peer cluster, rather than the local cluster"), "{error}");
    let same = edit_of("west", &endpoint_of(&world, "west"));
    let error = edit(&world, same, Default::default()).await.unwrap_err();
    assert!(error.to_string().contains("already configured in site replication"), "{error}");
}

#[tokio::test]
async fn a_new_endpoint_must_be_reachable_and_belong_to_the_peer() {
    let (world, _peer) = world_with_peer().await;
    let error = edit(&world, edit_of("west", "http://127.0.0.1:1"), Default::default()).await.unwrap_err();
    assert!(error.to_string().contains("not reachable"), "{error}");

    let (_other, address) = peer::start("elsewhere").await;
    let error = edit(&world, edit_of("west", &format!("http://{address}")), Default::default()).await.unwrap_err();
    assert!(error.to_string().contains("does not belong to deployment expected: west (found elsewhere)"), "{error}");

    let error = edit(&world, edit_of("west", "not a url"), Default::default()).await.unwrap_err();
    assert!(error.to_string().contains("unable to create site client for Dublin"), "{error}");
    assert_ne!(endpoint_of(&world, "west"), "not a url");
}

#[tokio::test]
async fn a_new_endpoint_is_saved_sent_to_the_peers_and_followed_by_the_replication_targets() {
    let (world, peer) = world_with_peer().await;
    let old_host = host_of(&endpoint_of(&world, "west"));
    world.objects.add_bucket("photos", Timestamp::from_secs_nanos(1_700_000_000, 0));
    world.objects.add_bucket("plain", Timestamp::from_secs_nanos(1_700_000_000, 0));
    world.targets.hold("photos", target_to("photos", &old_host));
    let (moved, address) = peer::start("west").await;

    let status = edit(&world, edit_of("west", &format!("http://{address}")), Default::default()).await.unwrap();
    assert!(status.success, "{status:?}");
    assert!(status.status.contains(&format!("endpoint http://{address} for peer Dublin")), "{}", status.status);
    assert_eq!(endpoint_of(&world, "west"), format!("http://{address}"));
    assert_eq!(edits_received(&moved).iter().map(|info| info.endpoint.clone()).collect::<Vec<_>>(), vec![format!("http://{address}")], "the peer is told at its new address");
    assert!(edits_received(&peer).is_empty(), "nothing goes to the old address");

    let targets = world.targets.set_calls();
    assert_eq!(targets.len(), 1);
    assert_eq!((targets[0].0.as_str(), targets[0].1.endpoint.clone(), targets[0].2), ("photos", address.clone(), true), "the target follows the endpoint");
    assert!(world.meta.writes().iter().any(|write| matches!(write, Write::Update { bucket, file, .. } if bucket == "photos" && file == BUCKET_TARGETS_FILE)), "the targets are stored in the bucket metadata");
}

#[tokio::test]
async fn the_sync_mode_and_the_bandwidth_of_a_peer_reach_its_targets() {
    let (world, _peer) = world_with_peer().await;
    let host = host_of(&endpoint_of(&world, "west"));
    world.objects.add_bucket("photos", Timestamp::from_secs_nanos(1_700_000_000, 0));
    world.targets.hold("photos", target_to("photos", &host));

    let sync = admin_types::PeerInfo { sync_state: admin_types::SYNC_ENABLED, ..edit_of("west", "") };
    let status = edit(&world, sync, Default::default()).await.unwrap();
    assert!(status.success && status.status.contains("sync state enable for peer Dublin"), "{status:?}");
    let sync_target = world.targets.set_calls().pop().unwrap().1;
    assert!(sync_target.replication_sync);
    let state = world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap();
    assert_eq!(state.sync_state, admin_types::SYNC_ENABLED);

    let limit = admin_types::PeerInfo { default_bandwidth: admin_types::BucketBandwidth { limit: 4096, is_set: true, ..Default::default() }, ..edit_of("west", "") };
    let status = edit(&world, limit.clone(), Default::default()).await.unwrap();
    assert!(status.success && status.status.contains("default bandwidth 4096 for peer Dublin"), "{status:?}");
    assert_eq!(world.targets.set_calls().pop().unwrap().1.bandwidth_limit, 4096);

    let on_self = admin_types::PeerInfo { deployment_id: LOCAL_ID.into(), ..limit };
    let error = edit(&world, on_self, Default::default()).await.unwrap_err();
    assert!(error.to_string().contains("expecting a peer deployment-id to be specified for restricting bandwidth"), "{error}");
}

#[tokio::test]
async fn the_replication_of_expiry_rules_is_switched_for_all_peers_and_never_twice() {
    let (world, peer) = world_with_peer().await;
    let enable = admin_types::SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    let status = edit(&world, admin_types::PeerInfo::default(), enable.clone()).await.unwrap();
    assert!(status.success && status.status.contains("replicate-ilm-expiry: true"), "{status:?}");
    assert!(world.site.clone_state().peers.values().all(|site| site.replicate_ilm_expiry));
    assert!(edits_received(&peer).iter().all(|info| info.replicate_ilm_expiry), "the peer is told");

    let again = edit(&world, admin_types::PeerInfo::default(), enable).await.unwrap();
    assert!(!again.success && again.err_detail.contains("ILM expiry already set to true"), "{again:?}");
    let disable = admin_types::SREditOptions { disable_ilm_expiry_replication: true, ..Default::default() };
    let status = edit(&world, admin_types::PeerInfo::default(), disable).await.unwrap();
    assert!(status.success && status.status.contains("replicate-ilm-expiry: false"), "{status:?}");
}

#[tokio::test]
async fn an_edit_that_could_not_be_completed_says_which_part_failed() {
    let (world, peer) = world_with_peer().await;
    let enable = admin_types::SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    peer.refuse("edit");
    let status = edit(&world, admin_types::PeerInfo::default(), enable).await.unwrap();
    assert!(status.success && status.status.contains("partially failed for few remote sites"), "{status:?}");

    let (world, _peer) = world_with_peer().await;
    world.objects.fail("put");
    let enable = admin_types::SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    let status = edit(&world, admin_types::PeerInfo::default(), enable).await.unwrap();
    assert!(!status.success && status.err_detail.contains("unable to save cluster-replication state on local"), "{status:?}");

    let (world, _peer) = world_with_peer().await;
    world.objects.fail("list_buckets");
    let (_moved, address) = peer::start("west").await;
    let status = edit(&world, edit_of("west", &format!("http://{address}")), Default::default()).await.unwrap();
    assert!(!status.success && status.err_detail.contains("unable to update peer targets on local"), "{status:?}");

    let (world, _peer) = world_with_peer().await;
    let host = host_of(&endpoint_of(&world, "west"));
    world.objects.add_bucket("photos", Timestamp::from_secs_nanos(1_700_000_000, 0));
    world.targets.hold("photos", target_to("photos", &host));
    world.targets.refuse_set();
    let (_moved, address) = peer::start("west").await;
    let status = edit(&world, edit_of("west", &format!("http://{address}")), Default::default()).await.unwrap();
    assert!(status.success, "a target that cannot be updated is logged: {status:?}");
    assert!(world.targets.set_calls().is_empty());
}

#[tokio::test]
async fn a_peer_told_about_an_edit_keeps_the_endpoints_and_the_expiry_setting_it_is_given() {
    let (world, _peer) = world_with_peer().await;
    let site = &world.site;
    let told = admin_types::PeerInfo { deployment_id: "west".into(), endpoint: "http://moved.example".into(), replicate_ilm_expiry: true, ..Default::default() };
    site.peer_edit_req(told.clone()).await.unwrap();
    let state = site.clone_state();
    assert_eq!(state.peers["west"].endpoint, "http://moved.example");
    assert!(state.peers.values().all(|peer| peer.replicate_ilm_expiry));
    site.peer_edit_req(told.clone()).await.unwrap();

    world.objects.fail("put");
    let error = site.peer_edit_req(admin_types::PeerInfo { replicate_ilm_expiry: false, ..told }).await.unwrap_err();
    assert!(error.to_string().contains("unable to save cluster-replication state to drive on London"), "{error}");
}

#[tokio::test]
async fn a_state_edit_of_a_peer_is_applied_only_when_it_is_newer() {
    let (world, _peer) = world_with_peer().await;
    let site = &world.site;
    let before = site.clone_state();
    let mut peers = before.peers.clone();
    peers.get_mut("west").unwrap().replicate_ilm_expiry = true;
    peers.insert("stranger".into(), admin_types::PeerInfo { deployment_id: "stranger".into(), replicate_ilm_expiry: true, ..Default::default() });
    let request = |updated_at| admin_types::SRStateEditReq { peers: peers.clone(), updated_at };

    site.peer_state_edit_req(request(before.updated_at)).await.unwrap();
    assert!(!site.clone_state().peers["west"].replicate_ilm_expiry, "an edit that is not newer is skipped");
    let newer = before.updated_at + chrono::Duration::seconds(5);
    site.peer_state_edit_req(request(newer)).await.unwrap();
    let after = site.clone_state();
    assert!(after.peers["west"].replicate_ilm_expiry && !after.peers.contains_key("stranger"));
    assert_eq!(after.updated_at, newer);

    world.objects.fail("put");
    let error = site.peer_state_edit_req(request(newer + chrono::Duration::seconds(5))).await.unwrap_err();
    assert!(error.to_string().contains("unable to save cluster-replication state to drive on London"), "{error}");
}
