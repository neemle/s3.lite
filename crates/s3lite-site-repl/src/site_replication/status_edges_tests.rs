//! The edges of the status of a setup: a group no site gives a policy, the peer that is down, the metrics of the replication, the
//! entities a report keeps, and the replication targets an unlink removes.
use super::cors_replication::{collect_status_stats, targets_to_remove};
use super::site_meta_info_collector::SiteMetaInfoCollector;
use super::sr_status_info::SrStatusInfo;
use super::world_tests::peer::Call;
use super::world_tests::*;
use super::{SrGroupStatsSummary, SrILMExpiryRuleStatsSummary};
use crate::{RemoteTargetHealth as _, admin_types};
use s3lite_ctx::Ctx;
use std::collections::HashMap;

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn groups() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { users: true, policies: true, groups: true, ..Default::default() }
}

async fn status(world: &World, options: admin_types::SRStatusOptions) -> crate::prelude::Result<SrStatusInfo> {
    world.site.compute_site_replication_status(repl_of(world), &world.layer, options).await
}

#[tokio::test]
async fn a_group_that_has_members_but_no_policy_anywhere_is_reported_as_held_by_the_site_that_has_it() {
    let (world, peer) = world_with_peer().await;
    let alice = admin_types::AddOrUpdateUserReq { secret_key: "alice-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() };
    world.iam.create_user(&Ctx::background(), "alice", alice).await.unwrap();
    world.iam.add_users_to_group(&Ctx::background(), "ops", vec!["alice".into()]).await.unwrap();
    *peer.meta_info.lock() = admin_types::SRInfo::default();
    let info = status(&world, groups()).await.unwrap();
    let ops = &info.group_stats["ops"];
    assert!(ops[LOCAL_ID].has_group && ops[LOCAL_ID].group_desc_mismatch, "the group is here and the peer lacks it");
}

#[tokio::test]
async fn a_peer_that_is_down_is_reported_as_an_empty_site_without_being_asked() {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    let endpoint = url::Url::parse(&world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint).unwrap();
    world.targets.mark_offline(&endpoint);
    let info = status(&world, groups()).await.unwrap();
    assert!(info.user_stats["alice"][LOCAL_ID].has_user && !info.user_stats["alice"]["west"].has_user);
    assert!(peer.calls().iter().all(|call| !matches!(call, Call::MetaInfo)), "a peer that is down is not asked");
}

#[tokio::test]
async fn the_metrics_of_the_replication_are_part_of_the_status_when_they_are_asked_for() {
    let (world, _peer) = world_with_peer().await;
    let peers = world.install_notifications();
    *peers.metrics.lock() = vec![(5, 50), (6, 7)];
    let without = status(&world, groups()).await.unwrap();
    assert_eq!(without.metrics.replica_count, 0, "the metrics are not asked for");
    let with = status(&world, admin_types::SRStatusOptions { metrics: true, ..groups() }).await.unwrap();
    assert_eq!((with.metrics.replica_count, with.metrics.replica_size), (11, 57));
}

#[test]
fn a_report_keeps_the_entities_that_differ_or_that_were_asked_for() {
    let mut sinfo = SrStatusInfo::default();
    let mut by_description = SrGroupStatsSummary::default();
    by_description.sr_group_stats_summary.group_desc_mismatch = true;
    sinfo.group_stats.insert("differs-in-members".into(), HashMap::from([("a".to_string(), by_description)]));
    sinfo.group_stats.insert("equal".into(), HashMap::from([("a".to_string(), SrGroupStatsSummary::default())]));
    let mut by_rule = SrILMExpiryRuleStatsSummary::default();
    by_rule.srilm_expiry_stats_summary.ilm_expiry_rule_mismatch = true;
    sinfo.ilm_expiry_rules_stats.insert("rule-that-differs".into(), HashMap::from([("a".to_string(), by_rule)]));
    sinfo.ilm_expiry_rules_stats.insert("rule-that-is-equal".into(), HashMap::from([("a".to_string(), SrILMExpiryRuleStatsSummary::default())]));

    let mut info = admin_types::SRStatusInfo::default();
    collect_status_stats(&mut info, &sinfo, &admin_types::SRStatusOptions::default());
    assert_eq!(info.group_stats.keys().cloned().collect::<Vec<_>>(), vec!["differs-in-members".to_string()]);
    assert_eq!(info.ilm_expiry_stats.keys().cloned().collect::<Vec<_>>(), vec!["rule-that-differs".to_string()]);

    let mut asked = admin_types::SRStatusInfo::default();
    collect_status_stats(&mut asked, &sinfo, &admin_types::SRStatusOptions { entity: admin_types::SR_GROUP_ENTITY.into(), ..Default::default() });
    assert_eq!(asked.group_stats.len(), 2, "every group is kept when the groups are what was asked for");
    assert_eq!(asked.ilm_expiry_stats.len(), 1);
}

#[tokio::test]
async fn only_the_targets_to_the_removed_endpoints_are_removed_unless_the_site_leaves() {
    let (world, _peer) = world_with_peer().await;
    let target = |arn: &str, host: &str, secure: bool, type_: admin_types::ServiceType| admin_types::BucketTarget { source_bucket: "photos".into(), target_bucket: "photos".into(), endpoint: host.into(), secure, type_, arn: arn.into(), ..Default::default() };
    world.targets.hold("photos", target("to-dublin", "dublin.example:9000", false, admin_types::REPLICATION_SERVICE));
    world.targets.hold("photos", target("other-host", "paris.example:9000", false, admin_types::REPLICATION_SERVICE));
    world.targets.hold("photos", target("other-scheme", "dublin.example:9000", true, admin_types::REPLICATION_SERVICE));
    world.targets.hold("photos", target("other-type", "dublin.example:9000", false, admin_types::ServiceType::from_static("other")));
    let endpoints = vec!["http://dublin.example:9000".to_string()];

    let mut gone: Vec<String> = targets_to_remove(repl_of(&world), &endpoints, false).into_keys().collect();
    gone.sort();
    assert_eq!(gone, vec!["to-dublin".to_string()]);
    assert_eq!(targets_to_remove(repl_of(&world), &endpoints, true).len(), 4, "a site that leaves removes all of them");
}

#[tokio::test]
async fn the_metadata_of_iam_is_cached_only_for_a_request_that_is_about_iam_alone() {
    let world = World::new().await;
    let wants = |options: admin_types::SRStatusOptions| {
        SiteMetaInfoCollector { site: &world.site, replication: repl_of(&world), object_layer: &world.layer, options: &options }.wants_iam_cache()
    };
    assert!(wants(groups()));
    assert!(!wants(admin_types::SRStatusOptions { buckets: true, ..groups() }), "buckets are asked for as well");
    assert!(!wants(admin_types::SRStatusOptions { users: true, groups: true, ..Default::default() }), "no policies");
    assert!(!wants(admin_types::SRStatusOptions { users: true, policies: true, ..Default::default() }), "no groups");
    assert!(!wants(admin_types::SRStatusOptions { groups: true, policies: true, ..Default::default() }), "no users");
}
