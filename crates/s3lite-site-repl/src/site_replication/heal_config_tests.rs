//! The healing of one configuration of a bucket (its tags here) across the sites: the latest state is sent to the peers that
//! hold an older one, this site stores it when a peer holds a newer one, and the states that cannot be ordered are left alone.
use super::world_tests::peer::{Call, PeerState};
use super::world_tests::*;
use super::{SrBucketMetaInfo, SrBucketStatsSummary, SrStatusInfo};
use crate::{BUCKET_TAGGING_CONFIG, RemoteTargetHealth as _, admin_types};
use base64::Engine;
use s3lite_time::Timestamp;
use std::collections::HashMap;

const BUCKET: &str = "photos";
const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";

fn at(secs: i64) -> Timestamp {
    if secs == 0 { Timestamp::default() } else { Timestamp::from_secs_nanos(secs, 0) }
}

fn encoded(text: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(text))
}

/// What a site reports about the bucket: when it was made, and its tags with the time they were set.
fn reported(created: i64, tags: Option<String>, tags_at: i64) -> SrBucketStatsSummary {
    let sr_bucket_info = admin_types::SRBucketInfo { bucket: BUCKET.into(), created_at: at(created), tags, tag_config_updated_at: at(tags_at), ..Default::default() };
    SrBucketStatsSummary { meta: SrBucketMetaInfo { sr_bucket_info, deployment_id: String::new() }, ..Default::default() }
}

fn status_of(reports: Vec<(&str, SrBucketStatsSummary)>) -> SrStatusInfo {
    let site = |name: &str, id: &str| (id.to_string(), admin_types::PeerInfo { name: name.into(), deployment_id: id.into(), ..Default::default() });
    SrStatusInfo {
        enabled: true,
        sites: HashMap::from([site("London", LOCAL_ID), site("Dublin", "west")]),
        bucket_stats: HashMap::from([(BUCKET.to_string(), reports.into_iter().map(|(id, summary)| (id.to_string(), summary)).collect())]),
        ..Default::default()
    }
}

fn heal_item(peer: &PeerState) -> Vec<admin_types::SRBucketMeta> {
    peer.calls().into_iter().filter_map(|call| if let Call::BucketMeta(item) = call { Some(item) } else { None }).collect()
}

async fn heal(world: &World, info: &SrStatusInfo) {
    world.site.heal_bucket_config(&crate::GLOBAL_CONTEXT, BUCKET, BUCKET_TAGGING_CONFIG, info).await.unwrap();
}

fn parsed_writes(world: &World) -> Vec<Write> {
    world.meta.writes().into_iter().filter(|write| matches!(write, Write::Parsed { .. })).collect()
}

#[tokio::test]
async fn a_site_that_is_in_no_setup_heals_no_configuration() {
    let world = World::new().await;
    heal(&world, &status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500))])).await;
    assert!(parsed_writes(&world).is_empty());
}

#[tokio::test]
async fn the_latest_tags_are_sent_to_the_peer_that_holds_older_ones() {
    let (world, peer) = world_with_peer().await;
    let info = status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500)), ("west", reported(100, None, 0))]);
    heal(&world, &info).await;
    let items = heal_item(&peer);
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].bucket.as_str(), items[0].type_.as_str(), items[0].updated_at), (BUCKET, admin_types::SR_BUCKET_META_TYPE_TAGS, at(500)));
    assert_eq!(items[0].tags, encoded(TAGS));
    assert!(parsed_writes(&world).is_empty(), "this site holds the latest tags: it stores nothing");
}

#[tokio::test]
async fn tags_a_peer_holds_newer_are_stored_here() {
    let (world, peer) = world_with_peer().await;
    let info = status_of(vec![(LOCAL_ID, reported(100, None, 0)), ("west", reported(100, encoded(TAGS), 500))]);
    heal(&world, &info).await;
    assert!(heal_item(&peer).is_empty());
    assert_eq!(parsed_writes(&world), vec![Write::Parsed { bucket: BUCKET.into(), file: BUCKET_TAGGING_CONFIG.into(), data: TAGS.as_bytes().to_vec(), at: Some(at(500)) }]);

    let (world, _peer) = world_with_peer().await;
    world.meta.refuse("parsed");
    heal(&world, &info).await;
    assert!(parsed_writes(&world).is_empty(), "a failing store is logged, the heal goes on");
}

#[tokio::test]
async fn sites_that_agree_or_cannot_be_ordered_are_left_alone() {
    let (world, peer) = world_with_peer().await;
    let agreeing = status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500)), ("west", reported(100, encoded(TAGS), 500))]);
    heal(&world, &agreeing).await;
    // nobody holds tags
    heal(&world, &status_of(vec![(LOCAL_ID, reported(100, None, 0)), ("west", reported(100, None, 0))])).await;
    // a peer that did not report the bucket, and one that reports no creation time
    heal(&world, &status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500))])).await;
    heal(&world, &status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500)), ("west", reported(0, None, 0))])).await;
    // tags set before the peer made its bucket belong to another bucket
    heal(&world, &status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500)), ("west", reported(900, None, 0))])).await;
    // a site that is not in the setup, and one with no name
    let mut with_stranger = status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500)), ("west", reported(100, encoded(TAGS), 500))]);
    with_stranger.bucket_stats.get_mut(BUCKET).unwrap().insert("stranger".into(), reported(100, encoded(TAGS), 800));
    with_stranger.bucket_stats.get_mut(BUCKET).unwrap().insert(String::new(), reported(100, encoded(TAGS), 900));
    heal(&world, &with_stranger).await;
    assert!(heal_item(&peer).is_empty() && parsed_writes(&world).is_empty());
}

#[tokio::test]
async fn a_peer_state_that_cannot_be_read_or_ordered_is_replaced_by_the_latest() {
    let (world, peer) = world_with_peer().await;
    let unreadable = status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500)), ("west", reported(100, Some("not base64!".into()), 400))]);
    heal(&world, &unreadable).await;
    // tags set before the bucket was made are not a valid state
    let unordered = status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500)), ("west", reported(300, encoded(TAGS), 200))]);
    heal(&world, &unordered).await;
    let items = heal_item(&peer);
    assert_eq!(items.len(), 2, "the peer is sent the latest tags both times");
    assert!(items.iter().all(|item| item.tags == encoded(TAGS) && item.updated_at == at(500)));
}

#[tokio::test]
async fn a_peer_that_cannot_be_reached_does_not_stop_the_heal() {
    let (world, peer) = world_with_peer().await;
    let info = status_of(vec![(LOCAL_ID, reported(100, encoded(TAGS), 500)), ("west", reported(100, None, 0))]);
    peer.refuse("bucket_meta");
    heal(&world, &info).await;
    assert_eq!(heal_item(&peer).len(), 1, "the peer was asked and refused");

    let (world, peer) = world_with_peer().await;
    let endpoint = url::Url::parse(&world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint).unwrap();
    world.targets.mark_offline(&endpoint);
    heal(&world, &info).await;
    assert!(heal_item(&peer).is_empty(), "no client reaches an offline peer");
}
