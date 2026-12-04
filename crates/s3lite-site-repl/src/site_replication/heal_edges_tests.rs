//! The edges of the healing of a setup: what a refresh does for a site that is in no setup, for a bucket that was deleted
//! after it was made, for a site whose own state is the one that differs, and the ILM expiry state that is sent once per run.
use super::world_tests::peer::{Call, PeerState};
use super::world_tests::*;
use super::{SrBucketMetaInfo, SrBucketStatsSummary, SrStatusInfo};
use crate::admin_types;
use s3lite_time::Timestamp;
use std::collections::HashMap;

const BUCKET: &str = "photos";

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + secs, 0)
}

fn flagged_state(updated: i64, flag: bool) -> admin_types::SRStateInfo {
    let peer = |id: &str| (id.to_string(), admin_types::PeerInfo { deployment_id: id.into(), name: id.into(), replicate_ilm_expiry: flag, ..Default::default() });
    admin_types::SRStateInfo { peers: [peer(LOCAL_ID), peer("west")].into_iter().collect(), updated_at: at(updated), ..Default::default() }
}

fn edit_states(peer: &PeerState) -> usize {
    peer.calls().into_iter().filter(|call| matches!(call, Call::EditState(_))).count()
}

fn tag_items(peer: &PeerState) -> usize {
    peer.calls().into_iter().filter(|call| matches!(call, Call::BucketMeta(item) if item.type_ == admin_types::SR_BUCKET_META_TYPE_TAGS)).count()
}

fn empty_info() -> SrStatusInfo {
    SrStatusInfo { enabled: true, ..Default::default() }
}

#[tokio::test]
async fn a_site_that_is_in_no_setup_has_nothing_to_heal_for_a_bucket() {
    let world = World::new().await;
    let info = empty_info();
    world.site.heal_cors_metadata(&world.layer, BUCKET, &info).await.unwrap();
    world.site.heal_bucket_ilm_expiry_when_replicated(&world.layer, BUCKET, &info).await;
    world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &info).await.unwrap();
    assert!(world.meta.writes().is_empty());
}

#[tokio::test]
async fn a_bucket_nobody_reports_has_no_expiry_rules_to_send() {
    let (world, peer) = world_with_peer().await;
    world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &empty_info()).await.unwrap();
    assert!(peer.calls().is_empty() && world.meta.writes().is_empty());

    // sites that report the bucket without any rule hold the same (empty) state
    let site = |id: &str| (id.to_string(), SrBucketStatsSummary { meta: SrBucketMetaInfo { sr_bucket_info: admin_types::SRBucketInfo { bucket: BUCKET.into(), created_at: at(1), ..Default::default() }, deployment_id: String::new() }, ..Default::default() });
    let mut info = empty_info();
    info.bucket_stats.insert(BUCKET.into(), HashMap::from([site(LOCAL_ID), site("west")]));
    info.sites = HashMap::from([(LOCAL_ID.to_string(), admin_types::PeerInfo { name: "London".into(), deployment_id: LOCAL_ID.into(), ..Default::default() })]);
    world.site.heal_bucket_ilm_expiry(&world.layer, BUCKET, &info).await.unwrap();
    // there is no rule to hold, so the peer is told that there is none, with the time of the latest (never set) update
    let told: Vec<_> = peer.calls().into_iter().filter_map(|call| if let Call::BucketMeta(item) = call { Some(item) } else { None }).collect();
    assert_eq!(told.len(), 1);
    assert_eq!((told[0].type_.as_str(), told[0].bucket.as_str(), told[0].expiry_lc_config.clone()), (admin_types::SR_BUCKET_META_LC_CONFIG, BUCKET, None));
}

#[tokio::test]
async fn a_site_whose_own_state_differs_from_the_latest_is_not_sent_the_state_it_holds() {
    let (world, peer) = world_with_peer().await;
    // the peer holds the latest state: it is the one this site follows, and this site is never sent a state by itself
    let info = SrStatusInfo { sites: HashMap::new(), peer_states: HashMap::from([(LOCAL_ID.to_string(), flagged_state(100, true)), ("west".to_string(), flagged_state(300, false))]), ..Default::default() };
    world.site.heal_ilm_expiry_config(&world.layer, &info).await.unwrap();
    assert_eq!(edit_states(&peer), 0);
}

#[tokio::test]
async fn the_expiry_state_is_sent_once_per_run_however_many_buckets_are_live() {
    let (world, peer) = world_with_peer().await;
    // this site replicates the expiry rules, the peer says it does not and its state is older
    let mut state = world.site.clone_state();
    state.peers.values_mut().for_each(|peer| peer.replicate_ilm_expiry = true);
    state.updated_at = at(900);
    world.site.save_to_disk(state).await.unwrap();
    peer.meta_info.lock().state = flagged_state(100, false);
    world.objects.add_bucket("photos", at(10));
    world.objects.add_bucket("logs", at(10));

    world.site.heal_buckets(&world.layer).await.unwrap();
    assert_eq!(edit_states(&peer), 1, "the state is healed once for the two buckets");
    let sent = peer.calls().into_iter().find_map(|call| if let Call::EditState(request) = call { Some(request) } else { None }).unwrap();
    assert!(sent.peers.values().all(|peer| peer.replicate_ilm_expiry), "the peer is sent the state of this site");
}

#[tokio::test]
async fn a_bucket_deleted_after_it_was_made_is_not_healed_as_a_live_bucket() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, at(200));
    let mut metadata = crate::new_bucket_metadata(BUCKET);
    metadata.created = at(200);
    metadata.tagging_config_xml = b"<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>".to_vec();
    metadata.tagging_config_updated_at = at(300);
    world.meta.store(metadata);
    peer.meta_info.lock().buckets.insert(BUCKET.into(), admin_types::SRBucketInfo { bucket: BUCKET.into(), created_at: at(100), ..Default::default() });
    // the layer lists the bucket as deleted after it was made
    world.objects.add_deleted_bucket(BUCKET, at(200), at(250));
    world.site.heal_buckets(&world.layer).await.unwrap();
    assert_eq!(tag_items(&peer), 0, "the tags of a deleted bucket are not sent");
}
