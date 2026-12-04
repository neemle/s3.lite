//! What a site sends to its peers when they join the group: the buckets with their configurations, and the IAM data.
use super::world_tests::peer::{Call, PeerState};
use super::world_tests::*;
use crate::{BUCKET_REPLICATION_CONFIG, UNKNOWN_IAM_USER_TYPE, admin_types};
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;
use std::sync::Arc;

async fn world_with_peer() -> (World, Arc<PeerState>) {
    let world = World::new().await;
    let (peer, address) = peer::start("west").await;
    world.join(&[("Dublin", "west", &format!("http://{address}"))]).await;
    (world, peer)
}

/// The IAM items a peer was sent, as (type, name).
fn items_sent(peer: &PeerState) -> Vec<(String, String)> {
    peer.calls().into_iter().filter_map(|call| if let Call::Revisions(items) = call { Some(items) } else { None }).flatten().collect()
}

#[tokio::test]
async fn the_iam_data_reaches_the_peers_in_the_order_the_peers_need_it() {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    world.site.sync_iam_to_all_peers().await.unwrap();
    let sent = items_sent(&peer);
    let position = |kind: &str, name: &str| sent.iter().position(|(item_kind, item_name)| item_kind == kind && (name.is_empty() || item_name == name)).unwrap_or_else(|| panic!("{kind} {name} was not sent: {sent:?}"));
    let policy = position(admin_types::SRIAM_ITEM_POLICY, "readers");
    let user = position(admin_types::SRIAM_ITEM_IAM_USER, "");
    let group = position(admin_types::SRIAM_ITEM_GROUP_INFO, "");
    let mappings: Vec<usize> = sent.iter().enumerate().filter(|(_, (kind, _))| kind == admin_types::SRIAM_ITEM_POLICY_MAPPING).map(|(index, _)| index).collect();
    let account = position(admin_types::SRIAM_ITEM_SVC_ACC, "");
    assert!(policy < user && user < group, "policies, then users, then groups: {sent:?}");
    assert_eq!(mappings.len(), 2, "the mapping of the group and that of the user: {sent:?}");
    assert!(group < mappings[0] && mappings[0] < account && account < mappings[1], "group mappings before the service accounts, user mappings after them: {sent:?}");
    assert!(sent.iter().all(|(kind, name)| !(kind == admin_types::SRIAM_ITEM_SVC_ACC && name == crate::SITE_REPLICATOR_SVC_ACC)), "the replicator account is on the peers already");
}

#[tokio::test]
async fn the_sync_stops_at_the_step_the_store_or_a_peer_fails_in() {
    let (world, peer) = world_with_peer().await;
    world.seed_iam().await;
    world.objects.fail("walk");
    for (step, error) in [
        ("users", world.site.sync_user_accounts().await.unwrap_err()),
        ("groups", world.site.sync_groups().await.unwrap_err()),
        ("group mappings", world.site.sync_policy_mappings(UNKNOWN_IAM_USER_TYPE, true).await.unwrap_err()),
        ("service accounts", world.site.sync_service_accounts().await.unwrap_err()),
    ] {
        assert!(error.to_string().to_lowercase().contains("faulty"), "{step}: {error}");
    }
    assert!(items_sent(&peer).is_empty(), "nothing is sent for what could not be read");
    world.objects.heal("walk");

    peer.refuse("revisions");
    assert!(world.site.sync_policies().await.is_err());
    assert!(world.site.sync_user_accounts().await.is_err());
    assert!(world.site.sync_groups().await.is_err());
    assert!(world.site.sync_policy_mappings(UNKNOWN_IAM_USER_TYPE, true).await.is_err());
    assert!(world.site.sync_service_accounts().await.is_err());
    assert!(world.site.sync_iam_to_all_peers().await.is_err());
    let calls = peer.calls().len();
    assert!(calls >= 6, "every step reached the peer: {calls}");
}

fn created() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 0)
}

fn bucket_ops(peer: &PeerState) -> Vec<(String, admin_types::BktOp)> {
    peer.calls().into_iter().filter_map(|call| if let Call::Bucket(pb::BucketOpRequest { bucket, operation, .. }) = call { Some((bucket, admin_types::BktOp::from(operation))) } else { None }).collect()
}

fn metadata_sent(peer: &PeerState) -> Vec<admin_types::SRBucketMeta> {
    peer.calls().into_iter().filter_map(|call| if let Call::BucketMeta(item) = call { Some(item) } else { None }).collect()
}

#[tokio::test]
async fn a_bucket_is_created_on_the_peers_with_replication_towards_them() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", created());
    world.site.sync_to_all_peers(world.site.deps().repl, admin_types::SRAddOptions::default()).await.unwrap();

    assert_eq!(bucket_ops(&peer), vec![("photos".to_string(), admin_types::MAKE_WITH_VERSIONING_BKT_OP), ("photos".to_string(), admin_types::CONFIGURE_REPL_BKT_OP)]);
    let writes = world.meta.writes();
    assert!(writes.contains(&Write::Saved { bucket: "photos".into() }), "versioning is switched on in the metadata of the local bucket: {writes:?}");
    assert!(writes.iter().any(|write| matches!(write, Write::Update { bucket, file, .. } if bucket == "photos" && file == BUCKET_REPLICATION_CONFIG)), "the replication rule is stored: {writes:?}");
    let targets = world.targets.set_calls();
    assert_eq!(targets.len(), 1);
    assert_eq!((targets[0].0.as_str(), targets[0].1.deployment_id.as_str(), targets[0].1.target_bucket.as_str()), ("photos", "west", "photos"));
    assert!(!targets[0].2, "the target is new");
}

#[tokio::test]
async fn the_configurations_of_a_bucket_follow_it_to_the_peers() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", created());
    let later = created() + chrono::Duration::seconds(30);
    let mut metadata = crate::new_bucket_metadata("photos");
    metadata.created = created();
    metadata.policy_config_json = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#.to_vec();
    metadata.policy_config_updated_at = later;
    metadata.tagging_config_xml = b"<Tagging><TagSet><Tag><Key>team</Key><Value>media</Value></Tag></TagSet></Tagging>".to_vec();
    metadata.tagging_config_updated_at = later;
    metadata.cors_config_xml = b"<CORSConfiguration><CORSRule><AllowedMethod>GET</AllowedMethod><AllowedOrigin>*</AllowedOrigin></CORSRule></CORSConfiguration>".to_vec();
    metadata.cors_config_updated_at = later;
    world.meta.store(metadata);
    world.site.sync_to_all_peers(world.site.deps().repl, admin_types::SRAddOptions::default()).await.unwrap();

    let sent = metadata_sent(&peer);
    let kinds: Vec<&str> = sent.iter().map(|item| item.type_.as_str()).collect();
    assert_eq!(kinds, vec![admin_types::SR_BUCKET_META_TYPE_POLICY, admin_types::SR_BUCKET_META_TYPE_TAGS, admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG]);
    assert!(sent.iter().all(|item| item.bucket == "photos" && item.updated_at == later));
    assert!(sent[1].tags.is_some() && sent[2].cors.is_some());
}

#[tokio::test]
async fn expiry_rules_are_sent_only_when_the_group_replicates_them() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("logs", created());
    let mut metadata = crate::new_bucket_metadata("logs");
    metadata.created = created();
    let expiry = b"<LifecycleConfiguration><Rule><ID>expire-old</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
    metadata.lifecycle_config = Some(std::sync::Arc::new(crate::internal::bucket::lifecycle::Lifecycle::unmarshal_xml_bytes(expiry).unwrap()));
    world.meta.store(metadata.clone());
    world.site.sync_to_all_peers(world.site.deps().repl, admin_types::SRAddOptions::default()).await.unwrap();
    assert!(metadata_sent(&peer).is_empty(), "expiry rules stay local unless asked for");
    // the make-bucket step of the first sync saved the metadata it loaded from the drives over the stored record
    world.meta.store(metadata);

    let options = admin_types::SRAddOptions { replicate_ilm_expiry: true, ..Default::default() };
    world.site.sync_to_all_peers(world.site.deps().repl, options).await.unwrap();
    let sent = metadata_sent(&peer);
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].type_.as_str(), sent[0].bucket.as_str()), (admin_types::SR_BUCKET_META_LC_CONFIG, "logs"));
    let rules = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, sent[0].expiry_lc_config.as_ref().unwrap()).unwrap();
    assert!(String::from_utf8(rules).unwrap().contains("expire-old"));
}

#[tokio::test]
async fn the_sync_of_a_bucket_reports_the_step_that_failed() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", created());
    let repl = world.site.deps().repl;
    let options = admin_types::SRAddOptions::default();

    world.objects.fail("list_buckets");
    assert!(world.site.list_buckets().await.is_err());
    assert!(world.site.sync_to_all_peers(repl, options.clone()).await.is_err());
    world.objects.heal("list_buckets");

    world.meta.unreadable();
    assert!(world.site.sync_bucket(repl, &world.layer, "photos", &options).await.is_err(), "the stored metadata cannot be read");
    assert!(peer.calls().is_empty());

    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", created());
    world.objects.fail("get_bucket_info");
    assert!(world.site.sync_bucket(repl_of(&world), &world.layer, "photos", &options).await.is_err(), "a bucket without a known creation time cannot be synced");
    assert!(peer.calls().is_empty());

    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket("photos", created());
    peer.refuse("bucket");
    assert!(world.site.sync_bucket(repl_of(&world), &world.layer, "photos", &options).await.is_err(), "a peer that refuses the bucket stops the sync");
}

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}
