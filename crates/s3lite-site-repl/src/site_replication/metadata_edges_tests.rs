//! The configuration files of a bucket across the sites: the replication event of each file, the latest state the sites
//! report, and which peers are pushed the latest state when the sites are healed.
use super::world_tests::peer::{Call, PeerState};
use super::world_tests::*;
use super::{SrBucketMetaInfo, SrBucketStatsSummary, SrStatusInfo};
use crate::{
    BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, BUCKET_VERSIONING_CONFIG, BucketConfigState, OBJECT_LOCK_CONFIG, admin_types, bucket_config_state_from_info, initial_bucket_config_replication_event,
    latest_bucket_config, new_bucket_config_replication_event,
};
use base64::Engine as _;
use s3lite_time::Timestamp;

const BUCKET: &str = "photos";
const BLUE: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";
const RED: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>red</Value></Tag></TagSet></Tagging>";

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + secs, 0)
}

fn encoded(text: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(text))
}

fn tagged(created: i64, tags: Option<String>, tags_at: i64) -> SrBucketStatsSummary {
    SrBucketStatsSummary { meta: SrBucketMetaInfo { sr_bucket_info: admin_types::SRBucketInfo { bucket: BUCKET.into(), created_at: at(created), tags, tag_config_updated_at: at(tags_at), ..Default::default() }, deployment_id: String::new() }, ..Default::default() }
}

fn info_of(sites: &[&str], reports: Vec<(&str, SrBucketStatsSummary)>) -> SrStatusInfo {
    let mut info = SrStatusInfo { enabled: true, ..Default::default() };
    info.sites = sites.iter().map(|id| (id.to_string(), admin_types::PeerInfo { deployment_id: id.to_string(), name: id.to_string(), ..Default::default() })).collect();
    info.bucket_stats.insert(BUCKET.into(), reports.into_iter().map(|(id, report)| (id.to_string(), report)).collect());
    info
}

fn tag_pushes(peer: &PeerState) -> usize {
    peer.calls().into_iter().filter(|call| matches!(call, Call::BucketMeta(item) if item.type_ == admin_types::SR_BUCKET_META_TYPE_TAGS)).count()
}

#[test]
fn the_event_of_a_file_carries_the_type_and_the_field_of_that_file() {
    let state = BucketConfigState { data: b"payload".to_vec(), at: at(5), real: true, valid: true, ..Default::default() };
    let encoded_payload = base64::engine::general_purpose::STANDARD.encode(b"payload");
    let event = |file: &str| new_bucket_config_replication_event(BUCKET, file, &state);

    let sse = event(BUCKET_SSE_CONFIG);
    assert_eq!((sse.type_.as_str(), sse.sse_config.clone()), (admin_types::SR_BUCKET_META_TYPE_SSE_CONFIG, Some(encoded_payload.clone())));
    let quota = event(BUCKET_QUOTA_CONFIG_FILE);
    assert_eq!((quota.type_.as_str(), quota.quota.clone()), (admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG, b"payload".to_vec()));
    let lock = event(OBJECT_LOCK_CONFIG);
    assert_eq!((lock.type_.as_str(), lock.object_lock_config.clone()), (admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG, Some(encoded_payload.clone())));
    let versioning = event(BUCKET_VERSIONING_CONFIG);
    assert_eq!((versioning.type_.as_str(), versioning.versioning.clone()), (admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG, Some(encoded_payload.clone())));
    let tags = event(BUCKET_TAGGING_CONFIG);
    assert_eq!((tags.type_.as_str(), tags.tags.clone()), (admin_types::SR_BUCKET_META_TYPE_TAGS, Some(encoded_payload)));
    let policy = event(BUCKET_POLICY_CONFIG);
    assert_eq!((policy.type_.as_str(), policy.policy.clone()), (admin_types::SR_BUCKET_META_TYPE_POLICY, b"payload".to_vec()));
    let unknown = event("not-a-config-file");
    assert!(unknown.type_.is_empty(), "a file that is not replicated has no event type");
    assert!(sse.updated_at == at(5) && sse.bucket == BUCKET);
}

#[test]
fn what_a_site_reports_of_a_file_it_does_not_replicate_is_no_state_at_all() {
    let info = admin_types::SRBucketInfo { bucket: BUCKET.into(), created_at: at(1), tags: encoded(BLUE), tag_config_updated_at: at(5), ..Default::default() };
    let state = bucket_config_state_from_info(BUCKET, "not-a-config-file", &info).unwrap();
    assert!(!state.candidate() && state.data.is_empty());
    let tagged = bucket_config_state_from_info(BUCKET, BUCKET_TAGGING_CONFIG, &info).unwrap();
    assert!(tagged.candidate() && tagged.real && tagged.data == BLUE.as_bytes());
}

#[test]
fn the_latest_state_comes_from_the_sites_of_the_setup_that_hold_one() {
    let info = info_of(&["a", "b", "c"], vec![]);
    assert!(!latest_bucket_config("other-bucket", BUCKET_TAGGING_CONFIG, &info).1, "no site reports the bucket");

    let info = info_of(&["a", "b", "c", ""], vec![("a", tagged(1, encoded(BLUE), 5)), ("b", tagged(1, encoded(RED), 9)), ("c", tagged(1, encoded(BLUE), 5)), ("", tagged(1, encoded(BLUE), 99)), ("stranger", tagged(1, encoded(BLUE), 99))]);
    let (latest, found) = latest_bucket_config(BUCKET, BUCKET_TAGGING_CONFIG, &info);
    assert!(found);
    assert_eq!((latest.data.as_slice(), latest.at), (RED.as_bytes(), at(9)), "the site with no name and the site that is not in the setup are not asked");

    let same = info_of(&["a", "b"], vec![("a", tagged(1, encoded(BLUE), 5)), ("b", tagged(1, encoded(BLUE), 5))]);
    let (latest, found) = latest_bucket_config(BUCKET, BUCKET_TAGGING_CONFIG, &same);
    assert!(found && latest.data == BLUE.as_bytes(), "two sites that hold the same state agree");

    let unusable = info_of(&["a"], vec![("a", tagged(1, Some("%%% not base64".into()), 5))]);
    assert!(!latest_bucket_config(BUCKET, BUCKET_TAGGING_CONFIG, &unusable).1, "a state that cannot be read is no state");
}

#[tokio::test]
async fn the_state_of_a_bucket_the_site_just_made_is_sent_only_when_there_is_something_to_say() {
    let world = World::new().await;
    let (repl, created) = (world.site.deps().repl, at(10));
    let mut metadata = crate::new_bucket_metadata(BUCKET);
    metadata.created = created;
    metadata.tagging_config_xml = BLUE.as_bytes().to_vec();
    metadata.tagging_config_updated_at = at(20);
    let (event, send) = initial_bucket_config_replication_event(repl, metadata.clone(), BUCKET_TAGGING_CONFIG).unwrap();
    assert!(send && event.type_ == admin_types::SR_BUCKET_META_TYPE_TAGS);

    // nothing configured and no tombstones kept: nothing to say; with tombstones kept the absence is said as well
    metadata.tagging_config_xml.clear();
    metadata.tagging_config_updated_at = at(20);
    let (_, send) = initial_bucket_config_replication_event(repl, metadata.clone(), BUCKET_TAGGING_CONFIG).unwrap();
    assert!(!send);
    repl.site_replication_metadata_tombstones.store(true, std::sync::atomic::Ordering::SeqCst);
    let (event, send) = initial_bucket_config_replication_event(repl, metadata.clone(), BUCKET_TAGGING_CONFIG).unwrap();
    assert!(send && event.tags.is_none());
    // a bucket whose file is neither configured nor ever changed has no state worth sending, tombstones or not
    metadata.tagging_config_updated_at = Timestamp::default();
    let (_, send) = initial_bucket_config_replication_event(repl, metadata, BUCKET_TAGGING_CONFIG).unwrap();
    assert!(!send);
}

#[tokio::test]
async fn the_peers_are_pushed_the_latest_state_only_when_it_is_newer_than_theirs_and_can_be_ordered() {
    let (world, peer) = world_with_peer().await;
    let heal = |reports: Vec<(&str, SrBucketStatsSummary)>| {
        let info = info_of(&[LOCAL_ID, "west", ""], reports);
        let site = world.site.clone();
        async move { site.heal_bucket_config(&s3lite_ctx::Ctx::background(), BUCKET, BUCKET_TAGGING_CONFIG, &info).await.unwrap() }
    };
    let local = || tagged(1, encoded(BLUE), 50);

    // the peer holds the same state: nothing is pushed
    heal(vec![(LOCAL_ID, local()), ("west", tagged(1, encoded(BLUE), 50))]).await;
    assert_eq!(tag_pushes(&peer), 0);
    // the peer holds an older one: it is pushed the latest
    heal(vec![(LOCAL_ID, local()), ("west", tagged(1, encoded(RED), 20))]).await;
    assert_eq!(tag_pushes(&peer), 1);
    // the peer reports a state that cannot be read, or one that cannot be ordered (changed before the bucket was made): both are replaced
    heal(vec![(LOCAL_ID, local()), ("west", tagged(1, Some("%%% not base64".into()), 20))]).await;
    assert_eq!(tag_pushes(&peer), 2);
    heal(vec![(LOCAL_ID, local()), ("west", tagged(30, encoded(RED), 20))]).await;
    assert_eq!(tag_pushes(&peer), 3, "{:?}", peer.calls());
    // the peer made its bucket after the latest change: that change is not for it
    heal(vec![(LOCAL_ID, local()), ("west", tagged(90, None, 0))]).await;
    assert_eq!(tag_pushes(&peer), 3);
    // the peer reports nothing of the bucket's creation: bucket healing covers it
    let mut unknown = tagged(1, None, 0);
    unknown.meta.sr_bucket_info.created_at = Timestamp::default();
    heal(vec![(LOCAL_ID, local()), ("west", unknown)]).await;
    assert_eq!(tag_pushes(&peer), 3);
    // sites that are in no setup, or have no name, are not healed; and when no site holds a state there is nothing to push
    heal(vec![(LOCAL_ID, local()), ("stranger", tagged(1, encoded(RED), 20)), ("", tagged(1, encoded(RED), 20))]).await;
    heal(vec![("west", tagged(1, None, 0))]).await;
    assert_eq!(tag_pushes(&peer), 3, "{:?}", peer.calls());
    // a peer with object lock configured is healed as any other: the lock only matters to the files that depend on it
    let mut locked = tagged(1, encoded(RED), 20);
    locked.meta.sr_bucket_info.object_lock_config = encoded("<ObjectLockConfiguration/>");
    heal(vec![(LOCAL_ID, local()), ("west", locked)]).await;
    assert_eq!(tag_pushes(&peer), 4);
    // the latest state is the deletion of the tags, and the peer's bucket was made at the very moment of it: the deletion is not
    // a change for a bucket that is born then
    heal(vec![(LOCAL_ID, tagged(1, None, 50)), ("west", tagged(50, None, 0)), ("", tagged(50, None, 0))]).await;
    assert_eq!(tag_pushes(&peer), 4);
}

#[tokio::test]
async fn this_site_is_healed_through_its_own_bucket_metadata_when_a_peer_holds_the_latest_state() {
    let (world, _peer) = world_with_peer().await;
    let info = info_of(&[LOCAL_ID, "west"], vec![(LOCAL_ID, tagged(1, encoded(RED), 20)), ("west", tagged(1, encoded(BLUE), 50))]);
    world.site.heal_bucket_config(&s3lite_ctx::Ctx::background(), BUCKET, BUCKET_TAGGING_CONFIG, &info).await.unwrap();
    assert!(world.meta.writes().iter().any(|write| matches!(write, Write::Parsed { bucket, file, data, .. } if bucket == BUCKET && file == BUCKET_TAGGING_CONFIG && data == BLUE.as_bytes())), "{:?}", world.meta.writes());

    // a site that is in no setup heals nothing
    let alone = World::new().await;
    alone.site.heal_bucket_config(&s3lite_ctx::Ctx::background(), BUCKET, BUCKET_TAGGING_CONFIG, &info).await.unwrap();
    assert!(alone.meta.writes().is_empty());
}

#[test]
fn the_latest_state_is_chosen_whatever_order_the_sites_are_met_in() {
    // the older state has the greater payload, so that only its time can put the newer one first
    let mut info = info_of(&["a", "b"], vec![("a", tagged(1, encoded(RED), 5)), ("b", tagged(1, encoded(BLUE), 9))]);
    // the sites are met in an order the test does not choose: exchanging what they hold gives both orders
    for _ in 0..2 {
        let (latest, found) = latest_bucket_config(BUCKET, BUCKET_TAGGING_CONFIG, &info);
        assert!(found);
        assert_eq!((latest.data.as_slice(), latest.at), (BLUE.as_bytes(), at(9)));

        let mut held = info.bucket_stats.get_mut(BUCKET).unwrap().values_mut();
        std::mem::swap(held.next().unwrap(), held.next().unwrap());
    }
}
