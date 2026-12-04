//! The healing of the IAM data: what a site sends to a peer whose report differs from its own, and what it leaves alone.
use super::world_tests::peer::PeerState;
use super::world_tests::*;
use crate::admin_types;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn iam_options() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { users: true, policies: true, groups: true, ..Default::default() }
}

/// The report of the local site as the peer reports it when it holds the same data.
async fn mirror_of(world: &World) -> admin_types::SRInfo {
    let mut report = world.site.site_replication_meta_info(repl_of(world), &world.layer, iam_options()).await.unwrap();
    report.deployment_id = "west".into();
    report
}

/// A site with IAM data and a peer that holds the very same data.
async fn mirrored() -> (World, Arc<PeerState>) {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    *peer.meta_info.lock() = mirror_of(&world).await;
    (world, peer)
}

fn later() -> Timestamp {
    Timestamp::now() + chrono::Duration::hours(1)
}

fn earlier() -> Timestamp {
    Timestamp::now() - chrono::Duration::hours(1)
}

fn of_kind(peer: &PeerState, kind: &str) -> Vec<admin_types::SRIAMItem> {
    peer.iam_items().into_iter().filter(|item| item.type_ == kind).collect()
}

fn mappings_sent(peer: &PeerState) -> Vec<(String, bool, String)> {
    let mut mappings: Vec<(String, bool, String)> = of_kind(peer, admin_types::SRIAM_ITEM_POLICY_MAPPING)
        .iter()
        .map(|item| item.policy_mapping.as_ref().unwrap())
        .map(|mapping| (mapping.user_or_group.clone(), mapping.is_group, mapping.policy.clone()))
        .collect();
    mappings.sort();
    mappings
}

#[tokio::test]
async fn a_peer_without_the_iam_data_is_sent_all_of_it() {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    world.site.heal_iam_system(repl_of(&world), &world.layer).await.unwrap();

    let policies = of_kind(&peer, admin_types::SRIAM_ITEM_POLICY);
    let readers = policies.iter().find(|item| item.name == "readers").expect("the policy is sent");
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&readers.policy).unwrap(), serde_json::to_value(reader_policy()).unwrap());
    let users = of_kind(&peer, admin_types::SRIAM_ITEM_IAM_USER);
    assert_eq!(users.len(), 1);
    let alice = users[0].iam_user.as_ref().unwrap();
    assert_eq!(alice.access_key, "alice");
    assert_eq!(alice.user_req.as_ref().unwrap().secret_key, "alice-secret-key");
    let groups = of_kind(&peer, admin_types::SRIAM_ITEM_GROUP_INFO);
    assert_eq!(groups.len(), 1);
    let devs = &groups[0].group_info.as_ref().unwrap().update_req;
    assert_eq!((devs.group.as_str(), devs.members.clone()), ("devs", vec!["alice".to_string()]));
    assert_eq!(mappings_sent(&peer), vec![("alice".to_string(), false, "readers".to_string()), ("devs".to_string(), true, "readers".to_string())]);
    let accounts = of_kind(&peer, admin_types::SRIAM_ITEM_SVC_ACC);
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].svc_acc_change.as_ref().unwrap().create.as_ref().unwrap().access_key, "alice-svc");
}

#[tokio::test]
async fn a_peer_that_holds_the_same_data_is_sent_nothing() {
    let (world, peer) = mirrored().await;
    world.site.heal_iam_system(repl_of(&world), &world.layer).await.unwrap();
    assert!(peer.iam_items().is_empty(), "{:?}", peer.iam_items());
}

#[tokio::test]
async fn a_peer_with_newer_data_is_never_overwritten() {
    let (world, peer) = mirrored().await;
    {
        let mut report = peer.meta_info.lock();
        let newer = later();
        report.policies.get_mut("readers").unwrap().updated_at = newer;
        report.policies.get_mut("readers").unwrap().policy = br#"{"Version":"2012-10-17","Statement":[]}"#.to_vec();
        report.user_info_map.get_mut("alice").unwrap().updated_at = newer;
        report.user_info_map.get_mut("alice").unwrap().status = "off".to_string().into();
        report.group_desc_map.get_mut("devs").unwrap().updated_at = newer;
        report.group_desc_map.get_mut("devs").unwrap().members.clear();
        report.user_policies.get_mut("alice").unwrap().updated_at = newer;
        report.user_policies.get_mut("alice").unwrap().policy = "writers".into();
        report.group_policies.get_mut("devs").unwrap().updated_at = newer;
        report.group_policies.get_mut("devs").unwrap().policy = "writers".into();
    }
    world.site.heal_iam_system(repl_of(&world), &world.layer).await.unwrap();
    assert!(peer.iam_items().is_empty(), "{:?}", peer.iam_items());
}

#[tokio::test]
async fn only_what_differs_on_the_peer_is_healed() {
    let (world, peer) = mirrored().await;
    {
        let mut report = peer.meta_info.lock();
        let older = earlier();
        report.policies.get_mut("readers").unwrap().updated_at = older;
        report.policies.get_mut("readers").unwrap().policy = br#"{"Version":"2012-10-17","Statement":[]}"#.to_vec();
        report.user_info_map.get_mut("alice").unwrap().updated_at = older;
        report.user_info_map.get_mut("alice").unwrap().status = "off".to_string().into();
        report.group_desc_map.get_mut("devs").unwrap().updated_at = older;
        report.group_desc_map.get_mut("devs").unwrap().members.clear();
        report.user_policies.get_mut("alice").unwrap().updated_at = older;
        report.user_policies.get_mut("alice").unwrap().policy = "writers".into();
        report.group_policies.remove("devs");
    }
    world.site.heal_iam_system(repl_of(&world), &world.layer).await.unwrap();

    let sent: Vec<(String, String)> = peer.iam_items().into_iter().map(|item| (item.type_.clone(), item.name.clone())).collect();
    assert_eq!(of_kind(&peer, admin_types::SRIAM_ITEM_POLICY).len(), 1, "{sent:?}");
    assert_eq!(of_kind(&peer, admin_types::SRIAM_ITEM_IAM_USER).len(), 1, "{sent:?}");
    assert_eq!(of_kind(&peer, admin_types::SRIAM_ITEM_GROUP_INFO).len(), 1, "{sent:?}");
    assert_eq!(of_kind(&peer, admin_types::SRIAM_ITEM_SVC_ACC).len(), 0, "{sent:?}");
    let kinds: Vec<(String, bool)> = mappings_sent(&peer).into_iter().map(|(name, is_group, _)| (name, is_group)).collect();
    assert_eq!(kinds, vec![("alice".to_string(), false), ("devs".to_string(), true)]);
}

#[tokio::test]
async fn the_heal_fails_when_the_status_cannot_be_computed_and_still_reports_the_deletions_that_failed() {
    let (world, peer) = mirrored().await;
    peer.refuse("meta_info");
    let error = world.site.heal_iam_system(repl_of(&world), &world.layer).await.unwrap_err();
    assert!(error.to_string().contains("meta_info refused"), "{error}");

    // a deletion that no peer accepts is reported together with the failed status
    world.iam.delete_user(&s3lite_ctx::Ctx::background(), "alice", false).await.unwrap();
    peer.refuse("revisions");
    let error = world.site.heal_iam_system(repl_of(&world), &world.layer).await.unwrap_err().to_string();
    assert!(error.contains("revisions refused") && error.contains("meta_info refused"), "{error}");
}

#[tokio::test]
async fn a_peer_that_refuses_the_items_does_not_stop_the_heal() {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    peer.refuse("revisions");
    world.site.heal_iam_system(repl_of(&world), &world.layer).await.unwrap();
    assert!(!peer.iam_items().is_empty(), "every item was tried");
}

#[tokio::test]
async fn a_deleted_user_is_deleted_on_the_peer_and_not_sent_again_once_acknowledged() {
    let (world, peer) = mirrored().await;
    world.iam.delete_user(&s3lite_ctx::Ctx::background(), "alice", false).await.unwrap();
    world.site.heal_iam_deletions(&s3lite_ctx::Ctx::background()).await.unwrap();
    let deleted = |peer: &PeerState| peer.iam_items().into_iter().filter(|item| item.iam_user.as_ref().is_some_and(|user| user.access_key == "alice" && user.is_delete_req)).count();
    assert_eq!(deleted(&peer), 1, "{:?}", peer.iam_items());
    world.site.heal_iam_deletions(&s3lite_ctx::Ctx::background()).await.unwrap();
    assert_eq!(deleted(&peer), 1, "the acknowledged deletion is not replayed");
}
