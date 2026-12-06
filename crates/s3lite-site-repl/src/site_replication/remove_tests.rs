//! Taking sites out of a group: the request an administrator makes, the one a peer gets, and the status of the group.
use super::world_tests::peer::{Call, PeerState};
use super::world_tests::*;
use crate::internal::bucket::replication as sreplication;
use crate::{BUCKET_REPLICATION_CONFIG, BUCKET_TARGETS_FILE, RemoteTargetHealth as _, admin_types};
use s3lite_time::Timestamp;
use std::sync::Arc;

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn created() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 0)
}

fn removal(site_names: &[&str], remove_all: bool) -> admin_types::SRRemoveReq {
    admin_types::SRRemoveReq { requesting_dep_id: String::new(), site_names: site_names.iter().map(|name| name.to_string()).collect(), remove_all }
}

fn target_to(world: &World, bucket: &str) -> admin_types::BucketTarget {
    let endpoint = world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint;
    admin_types::BucketTarget {
        source_bucket: bucket.into(),
        target_bucket: bucket.into(),
        endpoint: endpoint.trim_start_matches("http://").to_string(),
        secure: false,
        type_: admin_types::REPLICATION_SERVICE,
        arn: format!("arn:s3lite:replication::west:{bucket}"),
        deployment_id: "west".into(),
        ..Default::default()
    }
}

fn rule_to(arn: &str, id: &str) -> sreplication::Rule {
    sreplication::Rule { id: id.into(), destination: sreplication::Destination { bucket: arn.into(), arn: arn.into(), ..Default::default() }, ..Default::default() }
}

/// A group with the buckets `photos` and `logs`, each replicating to the peer.
async fn replicating_group() -> (World, Arc<PeerState>) {
    let (world, peer) = world_with_peer().await;
    for bucket in ["photos", "logs"] {
        world.objects.add_bucket(bucket, created());
        let target = target_to(&world, bucket);
        world.targets.hold(bucket, target);
    }
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Config(sreplication::Config { rules: vec![rule_to("arn:s3lite:replication::west:photos", "to-photos")], ..Default::default() }));
    (world, peer)
}

fn removals(peer: &PeerState) -> Vec<s3lite_sitepb::pb::RemoveRequest> {
    peer.calls().into_iter().filter_map(|call| if let Call::Remove(request) = call { Some(request) } else { None }).collect()
}

async fn remove(world: &World, request: admin_types::SRRemoveReq) -> crate::prelude::Result<admin_types::ReplicateRemoveStatus> {
    world.site.remove_peer_cluster(repl_of(world), &world.layer, request).await
}

#[tokio::test]
async fn a_removed_peer_is_unlinked_and_the_replication_towards_it_is_cleared() {
    let (world, peer) = replicating_group().await;
    let status = remove(&world, removal(&["Dublin"], false)).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_SUCCESS);
    assert!(status.err_detail.is_empty());

    let asked = removals(&peer);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].requesting_deployment_id, LOCAL_ID, "the peer is told who asks");
    let mut gone = world.targets.removed.lock().unwrap().clone();
    gone.sort();
    assert_eq!(gone, vec![("logs".to_string(), "arn:s3lite:replication::west:logs".to_string()), ("photos".to_string(), "arn:s3lite:replication::west:photos".to_string())]);
    let deletions = world.meta.writes().into_iter().filter(|write| matches!(write, Write::Delete { file, .. } if file == BUCKET_REPLICATION_CONFIG)).count();
    assert_eq!(deletions, 2, "a bucket whose rules all led to the peer has no replication configuration left");
    assert!(world.meta.writes().iter().any(|write| matches!(write, Write::Update { file, .. } if file == BUCKET_TARGETS_FILE)), "the targets are stored again");
    assert!(!world.site.cluster_info().enabled, "a group of one site is no group");
}

#[tokio::test]
async fn the_rules_that_lead_elsewhere_are_kept() {
    let (world, _peer) = replicating_group().await;
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Config(sreplication::Config { rules: vec![rule_to("arn:s3lite:replication::west:photos", "to-photos"), rule_to("arn:aws:s3:::elsewhere", "to-elsewhere")], ..Default::default() }));
    remove(&world, removal(&["Dublin"], false)).await.unwrap();
    let kept = world.meta.writes().into_iter().find_map(|write| if let Write::Update { file, data, .. } = write { (file == BUCKET_REPLICATION_CONFIG).then_some(data) } else { None }).expect("the replication configuration is stored again");
    let kept = String::from_utf8(kept).unwrap();
    assert!(kept.contains("to-elsewhere") && !kept.contains("to-photos"), "{kept}");
}

#[tokio::test]
async fn a_removal_is_refused_when_it_cannot_be_planned() {
    let world = World::new().await;
    assert_eq!(remove(&world, removal(&["Dublin"], false)).await.unwrap_err().to_string(), crate::ERR_SR_NOT_ENABLED.to_string());
    let (world, peer) = world_with_peer().await;
    assert!(remove(&world, removal(&["Nowhere"], false)).await.is_err(), "the site is not in the group");
    assert!(removals(&peer).is_empty());
}

#[tokio::test]
async fn a_peer_that_fails_to_unlink_leaves_a_partial_status_only_when_this_site_is_cleared() {
    let (world, peer) = replicating_group().await;
    peer.refuse("remove");
    let status = remove(&world, removal(&["Dublin"], false)).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_PARTIAL);
    assert!(status.err_detail.contains("unable to update peer Dublin"), "{status:?}");
    assert!(!world.site.cluster_info().enabled, "the local state is cleared");

    let (world, peer) = replicating_group().await;
    peer.refuse("remove");
    world.targets.refuse_remove();
    let error = remove(&world, removal(&["Dublin"], false)).await.unwrap_err();
    assert!(error.to_string().contains("unable to update peer"), "{error}");
    assert!(world.site.cluster_info().enabled, "nothing is cleared when this site could not clear its targets");

    let (world, _peer) = replicating_group().await;
    let offline = url::Url::parse(&world.site.cluster_info().sites[0].endpoint).unwrap();
    world.targets.mark_offline(&offline);
    let status = remove(&world, removal(&["Dublin"], false)).await.unwrap();
    assert!(status.err_detail.contains("unable to create site client for Dublin"), "{status:?}");

    let (world, _peer) = replicating_group().await;
    world.objects.fail("put");
    assert!(remove(&world, removal(&["Dublin"], false)).await.is_err(), "the state cannot be saved");
}

#[tokio::test]
async fn removing_all_sites_clears_this_site_whatever_the_peers_answer() {
    let (world, peer) = replicating_group().await;
    let status = remove(&world, removal(&[], true)).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_SUCCESS);
    assert_eq!(removals(&peer).len(), 1);
    assert!(!world.site.cluster_info().enabled);

    let (world, peer) = replicating_group().await;
    peer.refuse("remove");
    let status = remove(&world, removal(&[], true)).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_PARTIAL);
    assert!(status.err_detail.contains("unable to update peer Dublin"), "{status:?}");
    assert!(!world.site.cluster_info().enabled, "the local state is cleared although the peer failed");

    let (world, peer) = replicating_group().await;
    peer.refuse("remove");
    world.targets.refuse_remove();
    let status = remove(&world, removal(&[], true)).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_PARTIAL, "{status:?}");

    let (world, _peer) = replicating_group().await;
    world.objects.fail("delete");
    let status = remove(&world, removal(&[], true)).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_PARTIAL);
    assert!(status.err_detail.contains("unable to remove cluster-replication state on local"), "{status:?}");
}

#[tokio::test]
async fn a_peer_asked_to_remove_sites_validates_the_request_and_clears_its_side() {
    let world = World::new().await;
    assert_eq!(world.site.internal_remove_req(repl_of(&world), &world.layer, removal(&["Dublin"], false)).await.unwrap_err().to_string(), crate::ERR_SR_NOT_ENABLED.to_string());

    let (world, _peer) = replicating_group().await;
    let from = |requester: &str, names: &[&str], all: bool| admin_types::SRRemoveReq { requesting_dep_id: requester.into(), ..removal(names, all) };
    let error = world.site.internal_remove_req(repl_of(&world), &world.layer, from("stranger", &["Dublin"], false)).await.unwrap_err();
    assert_eq!(error.to_string(), crate::site_replication::constants::ERR_SR_REQUESTOR_NOT_FOUND.to_string());
    assert!(world.site.internal_remove_req(repl_of(&world), &world.layer, from("west", &["Nowhere"], false)).await.is_err());

    world.site.internal_remove_req(repl_of(&world), &world.layer, from("west", &["Dublin"], false)).await.unwrap();
    assert_eq!(world.targets.removed.lock().unwrap().len(), 2, "the targets towards the removed site are removed");
    assert_eq!(world.site.cluster_info().sites.iter().map(|site| site.name.as_str()).collect::<Vec<_>>(), vec!["London"], "the removed site is no longer in the group");

    let (world, _peer) = replicating_group().await;
    world.site.internal_remove_req(repl_of(&world), &world.layer, from("west", &["London"], false)).await.unwrap();
    assert!(!world.site.cluster_info().enabled, "a site that is asked to remove itself leaves the group");
    assert_eq!(world.targets.removed.lock().unwrap().len(), 2, "all its targets are removed");

    let (world, _peer) = replicating_group().await;
    world.objects.fail("put");
    let error = world.site.internal_remove_req(repl_of(&world), &world.layer, from("west", &["Dublin"], false)).await.unwrap_err();
    assert!(error.to_string().contains("unable to save cluster-replication state to drive on London"), "{error}");

    let (world, _peer) = replicating_group().await;
    world.targets.refuse_remove();
    assert!(world.site.internal_remove_req(repl_of(&world), &world.layer, from("west", &["Dublin"], false)).await.is_err());
}

#[tokio::test]
async fn the_removal_of_a_target_or_its_rules_tolerates_what_is_gone_already() {
    let (world, _peer) = replicating_group().await;
    let ghost = admin_types::BucketTarget { source_bucket: "photos".into(), ..Default::default() };
    world.site.remove_bucket_target(repl_of(&world), "arn:s3lite:replication::west:ghost", &ghost).await.unwrap();
    world.targets.refuse_remove();
    assert!(world.site.remove_bucket_target(repl_of(&world), "arn:s3lite:replication::west:photos", &target_to(&world, "photos")).await.is_err());

    let doomed = std::collections::HashMap::from([("arn:s3lite:replication::west:photos".to_string(), target_to(&world, "photos"))]);
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::NotConfigured);
    world.site.remove_replication_rules_to("photos", &doomed).await.unwrap();
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Failing);
    assert!(world.site.remove_replication_rules_to("photos", &doomed).await.is_err());
}

#[tokio::test]
async fn the_status_of_a_group_lists_what_differs_between_the_sites() {
    let world = World::new().await;
    let info = world.site.site_replication_status(repl_of(&world), &world.layer, admin_types::SRStatusOptions::default()).await.unwrap();
    assert!(!info.enabled && info.sites.is_nil() && info.stats_summary.is_nil());

    let (world, _peer) = world_with_peer().await;
    world.seed_iam().await;
    let options = admin_types::SRStatusOptions { users: true, groups: true, policies: true, ..Default::default() };
    let info = world.site.site_replication_status(repl_of(&world), &world.layer, options).await.unwrap();
    assert!(info.enabled);
    assert_eq!(info.sites.len(), 2);
    assert_eq!(info.stats_summary.len(), 2);
    assert_eq!(info.max_users, 2, "alice and her service account");
    assert!(info.user_stats.contains_key("alice") && info.group_stats.contains_key("devs") && info.policy_stats.contains_key("readers"), "the entities the peer lacks are listed");
    assert!(!info.user_stats["alice"]["west"].has_user && info.user_stats["alice"]["local"].has_user);
}

#[tokio::test]
async fn one_site_taken_out_of_three_leaves_a_group_of_the_two_that_remain() {
    let (world, west, east) = world_with_two_peers().await;
    let status = remove(&world, removal(&["Paris"], false)).await.unwrap();
    assert_eq!(status.status, admin_types::REPLICATE_REMOVE_STATUS_SUCCESS, "{status:?}");
    assert_eq!(removals(&east).len(), 1, "Paris is asked to unlink");
    let mut names: Vec<String> = world.site.cluster_info().sites.into_iter().map(|site| site.name).collect();
    names.sort();
    assert_eq!(names, vec!["Dublin".to_string(), "London".to_string()]);
    assert!(world.site.cluster_info().enabled);
    assert_eq!(removals(&west).len(), 1, "Dublin is told as well, with the site that goes");
}

#[tokio::test]
async fn a_removal_that_names_no_requesting_site_is_taken_as_the_administrator_asking() {
    let (world, _peer) = replicating_group().await;
    world.site.internal_remove_req(repl_of(&world), &world.layer, removal(&["Dublin"], false)).await.unwrap();
    assert_eq!(world.site.cluster_info().sites.iter().map(|site| site.name.as_str()).collect::<Vec<_>>(), vec!["London"]);
}
