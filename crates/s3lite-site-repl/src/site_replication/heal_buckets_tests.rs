//! The healing of the buckets of a setup: the expiry rules and their replication flag, CORS, the replication configuration,
//! and the refresh that runs all of it for every bucket on the schedule of the leader.
use super::world_tests::peer::{Call, PeerState};
use super::world_tests::*;
use super::{SrBucketMetaInfo, SrBucketStatsSummary, SrStatusInfo};
use crate::internal::bucket::replication as sreplication;
use crate::{RemoteTargetHealth as _, admin_types};
use base64::Engine;
use s3lite_time::Timestamp;
use std::collections::HashMap;

const BUCKET: &str = "photos";
const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

fn at(secs: i64) -> Timestamp {
    if secs == 0 { Timestamp::default() } else { Timestamp::from_secs_nanos(secs, 0) }
}

fn encoded(text: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(text))
}

fn sites() -> HashMap<String, admin_types::PeerInfo> {
    let site = |name: &str, id: &str| (id.to_string(), admin_types::PeerInfo { name: name.into(), deployment_id: id.into(), ..Default::default() });
    HashMap::from([site("London", LOCAL_ID), site("Dublin", "west")])
}

fn info_with(bucket_stats: Vec<(&str, SrBucketStatsSummary)>) -> SrStatusInfo {
    SrStatusInfo {
        enabled: true,
        sites: sites(),
        bucket_stats: HashMap::from([(BUCKET.to_string(), bucket_stats.into_iter().map(|(id, summary)| (id.to_string(), summary)).collect())]),
        ..Default::default()
    }
}

fn summary(info: admin_types::SRBucketInfo) -> SrBucketStatsSummary {
    SrBucketStatsSummary { meta: SrBucketMetaInfo { sr_bucket_info: info, deployment_id: String::new() }, ..Default::default() }
}

fn bucket(created: i64) -> admin_types::SRBucketInfo {
    admin_types::SRBucketInfo { bucket: BUCKET.into(), created_at: at(created), ..Default::default() }
}

fn bucket_meta_items(peer: &PeerState) -> Vec<admin_types::SRBucketMeta> {
    peer.calls().into_iter().filter_map(|call| if let Call::BucketMeta(item) = call { Some(item) } else { None }).collect()
}

fn west_endpoint(world: &World) -> url::Url {
    url::Url::parse(&world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint).unwrap()
}

fn state_of(updated: i64, flags: bool) -> admin_types::SRStateInfo {
    let peer = |id: &str| (id.to_string(), admin_types::PeerInfo { deployment_id: id.into(), replicate_ilm_expiry: flags, ..Default::default() });
    admin_types::SRStateInfo { peers: [peer(LOCAL_ID), peer("west")].into_iter().collect(), updated_at: at(updated), ..Default::default() }
}

fn edit_states(peer: &PeerState) -> usize {
    peer.calls().into_iter().filter(|call| matches!(call, Call::EditState(_))).count()
}

#[tokio::test]
async fn the_expiry_rule_setting_of_the_latest_state_is_sent_to_the_sites_that_differ() {
    let world = World::new().await;
    let mut info = SrStatusInfo { sites: sites(), peer_states: HashMap::from([(LOCAL_ID.to_string(), state_of(300, true)), ("west".to_string(), state_of(100, false))]), ..Default::default() };
    world.site.heal_ilm_expiry_config(&world.layer, &info).await.unwrap();

    let (world, peer) = world_with_peer().await;
    world.site.heal_ilm_expiry_config(&world.layer, &info).await.unwrap();
    let sent: Vec<_> = peer.calls().into_iter().filter_map(|call| if let Call::EditState(request) = call { Some(request) } else { None }).collect();
    assert_eq!(sent.len(), 1, "only the site that differs from the latest state is sent it");
    assert!(sent[0].peers.values().all(|peer| peer.replicate_ilm_expiry));

    // sites that agree are left alone
    info.peer_states.insert("west".into(), state_of(100, true));
    world.site.heal_ilm_expiry_config(&world.layer, &info).await.unwrap();
    assert_eq!(edit_states(&peer), 1);

    // a refusal is logged and does not fail the heal; a peer that is offline cannot be reached at all
    info.peer_states.insert("west".into(), state_of(100, false));
    peer.refuse("edit_state");
    world.site.heal_ilm_expiry_config(&world.layer, &info).await.unwrap();
    assert_eq!(edit_states(&peer), 2);
    world.targets.mark_offline(&west_endpoint(&world));
    let error = world.site.heal_ilm_expiry_config(&world.layer, &info).await.unwrap_err();
    assert!(error.to_string().contains("offline"), "{error}");
    assert_eq!(edit_states(&peer), 2, "no client reaches a peer that is offline");
}

#[tokio::test]
async fn the_latest_expiry_rules_of_a_bucket_are_sent_to_the_peers_and_stored_here() {
    let (world, peer) = world_with_peer().await;
    let rules = encoded("<LifecycleConfiguration/>");
    let mut local = bucket(100);
    local.expiry_lc_config = rules.clone();
    local.expiry_lc_config_updated_at = at(500);
    let info = info_with(vec![(LOCAL_ID, summary(local.clone())), ("west", summary(bucket(100)))]);
    world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &info).await.unwrap();
    let items = bucket_meta_items(&peer);
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].type_.as_str(), items[0].bucket.as_str(), items[0].updated_at), (admin_types::SR_BUCKET_META_LC_CONFIG, BUCKET, at(500)));
    assert_eq!(items[0].expiry_lc_config, rules);

    // the peer holds the newer rules: this site stores them
    let newer_rules = encoded("<LifecycleConfiguration><Rule/></LifecycleConfiguration>");
    let mut west = bucket(100);
    west.expiry_lc_config = newer_rules.clone();
    west.expiry_lc_config_updated_at = at(700);
    let newer_at_peer = info_with(vec![(LOCAL_ID, summary(local.clone())), ("west", summary(west))]);
    let before = world.meta.writes().len();
    world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &newer_at_peer).await.unwrap();
    assert_eq!(world.meta.writes()[before..].to_vec(), vec![Write::ExpiryRules { bucket: BUCKET.into(), rules: newer_rules.clone(), at: at(700) }]);
    world.meta.refuse("expiry");
    world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &newer_at_peer).await.unwrap();
    assert_eq!(world.meta.writes().len(), before + 1, "a failing store is logged");

    // the rules cannot be read
    let mut garbled = local.clone();
    garbled.expiry_lc_config = Some("not base64!".into());
    let error = world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &info_with(vec![(LOCAL_ID, summary(garbled)), ("west", summary(bucket(100)))])).await.unwrap_err();
    assert!(error.to_string().to_lowercase().contains("base64") || error.to_string().to_lowercase().contains("invalid"), "{error}");

    // the peer refuses: it is logged; a peer that is offline cannot be reached at all
    let sent = bucket_meta_items(&peer).len();
    peer.refuse("bucket_meta");
    world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &info).await.unwrap();
    assert_eq!(bucket_meta_items(&peer).len(), sent + 1);
    world.targets.mark_offline(&west_endpoint(&world));
    assert!(world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &info).await.is_err());
    assert_eq!(bucket_meta_items(&peer).len(), sent + 1);

    // a site that is in no setup heals nothing
    let world = World::new().await;
    world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &info).await.unwrap();
    assert!(world.meta.writes().is_empty());
}

#[tokio::test]
async fn the_cors_configuration_of_the_latest_site_is_sent_to_the_peers_and_applied_here() {
    let (world, peer) = world_with_peer().await;
    let mut local = bucket(100);
    local.cors_config = encoded(CORS);
    local.cors_config_updated_at = at(500);
    let info = info_with(vec![(LOCAL_ID, summary(local.clone())), ("west", summary(bucket(100)))]);
    world.site.heal_cors_metadata(&world.layer, BUCKET, &info).await.unwrap();
    let items = bucket_meta_items(&peer);
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].type_.as_str(), items[0].updated_at, items[0].cors.clone()), (admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG, at(500), encoded(CORS)));

    peer.refuse("bucket_meta");
    world.site.heal_cors_metadata(&world.layer, BUCKET, &info).await.unwrap();
    assert_eq!(bucket_meta_items(&peer).len(), 2, "a refusal is logged");
    world.targets.mark_offline(&west_endpoint(&world));
    assert!(world.site.heal_cors_metadata(&world.layer, BUCKET, &info).await.is_err(), "no client reaches a peer that is offline");
    assert_eq!(bucket_meta_items(&peer).len(), 2);

    // nobody holds a CORS configuration, or the sites agree
    let (world, peer) = world_with_peer().await;
    world.site.heal_cors_metadata(&world.layer, BUCKET, &info_with(vec![(LOCAL_ID, summary(bucket(100))), ("west", summary(bucket(100)))])).await.unwrap();
    world.site.heal_cors_metadata(&world.layer, BUCKET, &info_with(vec![(LOCAL_ID, summary(local.clone())), ("west", summary(local.clone()))])).await.unwrap();
    assert!(bucket_meta_items(&peer).is_empty());

    // a peer holds the newer one: it is applied here, whether it works or not
    let mut west = bucket(100);
    west.cors_config = encoded(CORS);
    west.cors_config_updated_at = at(700);
    let mut metadata = crate::new_bucket_metadata(BUCKET);
    metadata.created = at(100);
    world.objects.add_bucket(BUCKET, at(100));
    world.store_bucket_file(&metadata);
    let newer_at_peer = info_with(vec![(LOCAL_ID, summary(bucket(100))), ("west", summary(west))]);
    world.site.heal_cors_metadata(&world.layer, BUCKET, &newer_at_peer).await.unwrap();
    assert!(world.meta.writes().contains(&Write::Saved { bucket: BUCKET.into() }));
    let stored = world.meta.metadata.lock().unwrap().get(BUCKET).cloned().unwrap();
    assert_eq!((stored.cors_config_xml, stored.cors_config_updated_at), (CORS.as_bytes().to_vec(), at(700)), "the configuration of the peer is applied here");

    // a bucket this site does not have cannot take it; the heal goes on
    let (without_bucket, _peer) = world_with_peer().await;
    without_bucket.site.heal_cors_metadata(&without_bucket.layer, BUCKET, &newer_at_peer).await.unwrap();
    assert!(without_bucket.meta.writes().is_empty());
}

const TARGET_ARN: &str = "arn:s3lite:replication::west:photos";

/// A bucket with a target at `endpoint` (ARN `TARGET_ARN`) and a rule that points to `rule_arn`.
fn replicating_to_west(world: &World, rule_arn: &str, endpoint: &str) {
    world.targets.hold(BUCKET, admin_types::BucketTarget { source_bucket: BUCKET.into(), target_bucket: BUCKET.into(), endpoint: endpoint.into(), secure: false, type_: admin_types::REPLICATION_SERVICE, arn: TARGET_ARN.into(), deployment_id: "west".into(), ..Default::default() });
    let rule = sreplication::Rule { id: "site-repl-west".into(), destination: sreplication::Destination { bucket: rule_arn.into(), arn: rule_arn.into(), ..Default::default() }, ..Default::default() };
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Config(sreplication::Config { rules: vec![rule], ..Default::default() }));
}

fn host_of(world: &World) -> String {
    west_endpoint(world).to_string().trim_start_matches("http://").trim_end_matches('/').to_string()
}

async fn heal_replication(world: &World, info: &SrStatusInfo) -> crate::prelude::Result<()> {
    let options = crate::ValidateReplicationDestinationOptions { check_ready: true, ..Default::default() };
    world.site.heal_bucket_replication_config(&world.layer, BUCKET, info, &options).await
}

#[tokio::test]
async fn the_replication_of_a_bucket_is_configured_again_when_it_is_missing_stale_or_invalid() {
    let arn = TARGET_ARN;
    let agreeing = info_with(vec![(LOCAL_ID, summary(bucket(100))), ("west", summary(bucket(100)))]);

    // a site in no setup does nothing
    let world = World::new().await;
    heal_replication(&world, &agreeing).await.unwrap();
    assert!(world.targets.set_calls().is_empty());

    // no replication configuration: the target of the peer is made and the rule points to it
    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, at(100));
    heal_replication(&world, &agreeing).await.unwrap();
    let set = world.targets.set_calls();
    assert_eq!(set.len(), 1);
    assert_eq!((set[0].0.as_str(), set[0].1.deployment_id.as_str()), (BUCKET, "west"));
    assert!(world.meta.writes().iter().any(|write| matches!(write, Write::Update { bucket, file, .. } if bucket == BUCKET && file == crate::BUCKET_REPLICATION_CONFIG)), "the rule is stored");

    // a configuration that leads to the peer, with a target at its endpoint, and a target that validates: nothing to do
    let (world, _peer) = world_with_peer().await;
    replicating_to_west(&world, arn, &host_of(&world));
    heal_replication(&world, &agreeing).await.unwrap();
    assert!(world.targets.set_calls().is_empty() && world.meta.writes().is_empty());

    // a rule that is disabled leads nowhere, so it cannot be stale
    let (world, _peer) = world_with_peer().await;
    replicating_to_west(&world, "arn:s3lite:replication::gone:photos", &host_of(&world));
    if let Some(ReplicationAnswer::Config(config)) = world.meta.replication.lock().unwrap().as_mut() {
        config.rules[0].status = crate::s3_client::pkg::replication::DISABLED.to_string().into();
    }
    heal_replication(&world, &agreeing).await.unwrap();
    assert!(world.targets.set_calls().is_empty());

    let mismatch = |world: &World, info: &SrStatusInfo| {
        let (state, stats) = (world.site.clone_state(), info.bucket_stats[BUCKET].clone());
        let site = world.site.clone();
        async move {
            let options = crate::ValidateReplicationDestinationOptions { check_ready: true, ..Default::default() }; site.replication_config_mismatch(&state, BUCKET, &stats, &options).await.unwrap() }
    };

    // the sites disagree
    let (world, _peer) = world_with_peer().await;
    replicating_to_west(&world, arn, &host_of(&world));
    assert!(!mismatch(&world, &agreeing).await);
    let mut disagreeing = agreeing.clone();
    disagreeing.bucket_stats.get_mut(BUCKET).unwrap().get_mut("west").unwrap().replication_cfg_mismatch = true;
    assert!(mismatch(&world, &disagreeing).await, "the configuration is made again");

    // a rule to an ARN this site has no target for
    let (world, _peer) = world_with_peer().await;
    replicating_to_west(&world, "arn:s3lite:replication::gone:photos", &host_of(&world));
    assert!(mismatch(&world, &agreeing).await, "the stale rule is replaced");

    // a target at an endpoint that is no site's
    let (world, _peer) = world_with_peer().await;
    replicating_to_west(&world, arn, "elsewhere.example:9000");
    assert!(mismatch(&world, &agreeing).await, "the target follows the endpoint of the site");
    heal_replication(&world, &agreeing).await.unwrap();
    assert!(!world.targets.set_calls().is_empty(), "the target of the peer is updated");

    // a destination that does not validate
    let (world, _peer) = world_with_peer().await;
    replicating_to_west(&world, arn, &host_of(&world));
    *world.targets.validation.lock().unwrap() = Some((false, crate::APIError { code: "XS3liteAdminRemoteTargetNotVersioned".into(), ..Default::default() }));
    assert!(mismatch(&world, &agreeing).await);
    heal_replication(&world, &agreeing).await.unwrap();
    assert!(world.meta.writes().is_empty(), "a configuration that does not validate is not stored");

    // a configuration that cannot be read
    let (world, _peer) = world_with_peer().await;
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Failing);
    assert!(heal_replication(&world, &agreeing).await.is_err());
}
