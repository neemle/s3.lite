//! The edges of the healing of the IAM data: a policy mapping of a group that only some of three sites lack, users a site can
//! no longer read, temporary credentials and their parents, and the sites that are in no setup.
use super::heal_route::HealRoute;
use super::latest_entity::LatestEntity;
use super::world_tests::peer::PeerState;
use super::world_tests::*;
use super::{SrStatusInfo, SrUserStatsSummary};
use crate::admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::time::Duration;

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn earlier() -> Timestamp {
    Timestamp::now() - chrono::Duration::hours(1)
}

fn iam_options() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { users: true, policies: true, groups: true, ..Default::default() }
}

fn mappings_sent(peer: &PeerState) -> Vec<(String, bool, String)> {
    peer.iam_items().iter().filter(|item| item.type_ == admin_types::SRIAM_ITEM_POLICY_MAPPING).map(|item| item.policy_mapping.as_ref().unwrap()).map(|mapping| (mapping.user_or_group.clone(), mapping.is_group, mapping.policy.clone())).collect()
}

fn route() -> HealRoute<'static> {
    HealRoute { source: "London", target: "Dublin" }
}

fn latest_of(user: SrUserStatsSummary) -> LatestEntity<SrUserStatsSummary> {
    LatestEntity { deployment_id: LOCAL_ID.into(), updated_at: Timestamp::now(), stat: user }
}

#[tokio::test]
async fn a_group_mapping_is_sent_only_to_the_sites_that_differ_from_the_latest() {
    let (world, west, east) = world_with_two_peers().await;
    world.seed_iam().await;
    let mut report = world.site.site_replication_meta_info(repl_of(&world), &world.layer, iam_options()).await.unwrap();
    // Paris holds the mapping as this site does, but older: it is the same mapping, so it does not count as a site that differs
    let mut paris = report.clone();
    paris.deployment_id = "east".into();
    paris.group_policies.get_mut("devs").unwrap().updated_at = earlier();
    *east.meta_info.lock() = paris;
    // Dublin has the group without its mapping
    report.deployment_id = "west".into();
    report.group_policies.remove("devs");
    *west.meta_info.lock() = report;

    world.site.heal_iam_system(repl_of(&world), &world.layer).await.unwrap();
    // an item goes to every peer once for every site that differs: Dublin only, Paris holds the very same mapping
    assert_eq!(mappings_sent(&west), vec![("devs".to_string(), true, "readers".to_string())]);
    assert_eq!(mappings_sent(&east), vec![("devs".to_string(), true, "readers".to_string())]);
}

#[tokio::test]
async fn a_user_this_site_can_no_longer_read_is_not_sent_to_the_peers() {
    let (world, west) = world_with_peer().await;
    let stats = |updated_at: Timestamp, mismatch: bool| SrUserStatsSummary {
        sr_user_stats_summary: admin_types::SRUserStatsSummary { user_info_mismatch: mismatch, ..Default::default() },
        user_info: super::SrUserInfo { user_info: admin_types::UserInfo { updated_at, ..Default::default() }, deployment_id: String::new() },
        ..Default::default()
    };
    // the user was deleted here after the status was computed
    let mut info = SrStatusInfo { enabled: true, ..Default::default() };
    info.user_stats.insert("ghost".into(), HashMap::from([(LOCAL_ID.to_string(), stats(Timestamp::now(), false)), ("west".to_string(), stats(earlier(), true))]));
    world.site.heal_users(&world.layer, "ghost", &info).await.unwrap();
    assert!(west.iam_items().is_empty(), "{:?}", west.iam_items());

    // an identity store that cannot be read says nothing about the user either
    world.objects.fail_reads(true);
    assert!(world.site.user_heal_item("ghost", &latest_of(SrUserStatsSummary::default()), &route()).await.is_none());
    world.objects.fail_reads(false);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_has_expired_is_not_sent_and_a_valid_user_is() {
    let (world, _peer) = world_with_peer().await;
    let ctx = Ctx::background();
    let user = admin_types::AddOrUpdateUserReq { secret_key: "alice-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() };
    world.iam.create_user(&ctx, "alice", user).await.unwrap();
    let secret = crate::get_token_signing_key(&crate::AuthCtx::of(world.app)).unwrap();
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!((Timestamp::now() + chrono::Duration::seconds(2)).unix()));
    let session = crate::internal::auth::get_new_credentials_with_metadata(&mut claims, &secret).unwrap();
    let change = admin_types::SRSTSCredential { access_key: session.access_key.clone(), secret_key: session.secret_key.clone(), session_token: session.session_token.clone(), parent_user: "alice".into(), parent_policy_mapping: String::new() };
    world.site.peer_sts_acc_handler(Some(change), Timestamp::now()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(2600)).await;
    assert!(world.site.user_heal_item(&session.access_key, &latest_of(SrUserStatsSummary::default()), &route()).await.is_none(), "the session ran out");

    let (item, kind) = world.site.user_heal_item("alice", &latest_of(SrUserStatsSummary::default()), &route()).await.expect("a valid user is sent");
    assert_eq!(kind, "user");
    assert_eq!((item.type_.as_str(), item.iam_user.as_ref().unwrap().access_key.as_str()), (admin_types::SRIAM_ITEM_IAM_USER, "alice"));
}

#[tokio::test]
async fn the_policy_of_the_parent_of_a_temporary_credential_travels_with_it() {
    let world = World::new().await;
    world.seed_iam().await;
    // alice is an ordinary user holding `readers`, nobody is a virtual parent, and a service account is no parent at all
    assert_eq!(world.site.parent_policy_of("session", "alice", &route()).await, Some("readers".to_string()));
    assert_eq!(world.site.parent_policy_of("session", "nobody", &route()).await, Some(String::new()), "a parent that is not stored here is virtual: no policy is applied");
    assert_eq!(world.site.parent_policy_of("session", "alice-svc", &route()).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_temporary_credential_is_sent_with_the_policy_of_its_parent_and_is_skipped_without_one() {
    let (world, _peer) = world_with_peer().await;
    world.seed_iam().await;
    let secret = crate::get_token_signing_key(&crate::AuthCtx::of(world.app)).unwrap();
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!((Timestamp::now() + chrono::Duration::hours(1)).unix()));
    let session = crate::internal::auth::get_new_credentials_with_metadata(&mut claims, &secret).unwrap();
    let stored = |parent: &str| admin_types::SRSTSCredential { access_key: session.access_key.clone(), secret_key: session.secret_key.clone(), session_token: session.session_token.clone(), parent_user: parent.into(), parent_policy_mapping: String::new() };
    world.site.peer_sts_acc_handler(Some(stored("alice")), Timestamp::now() + chrono::Duration::hours(1)).await.unwrap();

    let (item, kind) = world.site.user_heal_item(&session.access_key, &latest_of(SrUserStatsSummary::default()), &route()).await.expect("the session is sent");
    assert_eq!(kind, "temporary credentials");
    let sent = item.sts_credential.as_ref().unwrap();
    assert_eq!((sent.access_key.as_str(), sent.parent_user.as_str(), sent.parent_policy_mapping.as_str()), (session.access_key.as_str(), "alice", "readers"));

    // a session of a parent that cannot be looked up is not sent
    let mut claims = serde_json::Map::new();
    claims.insert("exp".into(), serde_json::json!((Timestamp::now() + chrono::Duration::hours(1)).unix()));
    let other = crate::internal::auth::get_new_credentials_with_metadata(&mut claims, &secret).unwrap();
    let orphan = admin_types::SRSTSCredential { access_key: other.access_key.clone(), secret_key: other.secret_key.clone(), session_token: other.session_token.clone(), parent_user: "alice-svc".into(), parent_policy_mapping: String::new() };
    world.site.peer_sts_acc_handler(Some(orphan), Timestamp::now() + chrono::Duration::hours(1)).await.unwrap();
    assert!(world.site.user_heal_item(&other.access_key, &latest_of(SrUserStatsSummary::default()), &route()).await.is_none());
}

#[tokio::test]
async fn a_group_that_the_statuses_do_not_know_is_not_healed_and_a_site_in_no_setup_holds_no_latest() {
    let (world, west) = world_with_peer().await;
    world.site.heal_groups(&world.layer, "ghosts", &SrStatusInfo::default()).await.unwrap();
    assert!(west.iam_items().is_empty());

    let world = World::new().await;
    let stats = HashMap::from([(LOCAL_ID.to_string(), 5_i64), ("west".to_string(), 3)]);
    let stamp = |stamp: &i64| Timestamp::from_secs_nanos(*stamp, 0);
    assert!(world.site.latest_held_by_this_site(&stats, stamp).is_none(), "a site that is in no setup heals nothing");

    let (world, _peer) = world_with_peer().await;
    let held = world.site.latest_held_by_this_site(&stats, stamp).expect("this site holds the latest state");
    assert_eq!((held.deployment_id.as_str(), held.stat), (LOCAL_ID, 5));
    let newer_there = HashMap::from([(LOCAL_ID.to_string(), 5_i64), ("west".to_string(), 8)]);
    assert!(world.site.latest_held_by_this_site(&newer_there, stamp).is_none(), "another site holds the latest state");
}

#[tokio::test]
async fn a_deletion_is_sent_again_after_a_peer_failed_the_batch_or_some_of_its_items() {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    world.iam.delete_user(&Ctx::background(), "alice", false).await.unwrap();
    let deleted = |peer: &PeerState| peer.iam_items().into_iter().filter(|item| item.iam_user.as_ref().is_some_and(|user| user.access_key == "alice" && user.is_delete_req)).count();

    // the peer answers the question of what it holds and fails the items
    peer.refuse("revisions_batch");
    let error = world.site.heal_iam_deletions(&Ctx::background()).await.unwrap_err();
    assert!(error.to_string().contains("revisions_batch refused by the peer"), "{error}");

    // the peer takes the batch and reports an item it could not apply
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    world.iam.delete_user(&Ctx::background(), "alice", false).await.unwrap();
    peer.revision_errors.lock().push("alice: could not be deleted".into());
    let error = world.site.heal_iam_deletions(&Ctx::background()).await.unwrap_err();
    assert!(error.to_string().contains("alice: could not be deleted"), "{error}");
    assert_eq!(deleted(&peer), 1);
    peer.revision_errors.lock().clear();
    world.site.heal_iam_deletions(&Ctx::background()).await.unwrap();
    assert_eq!(deleted(&peer), 2, "the deletion that was not acknowledged is sent again");
}
