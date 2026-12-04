//! The edges of the changes a site applies when a peer sends them: CORS configurations that are stale or invalid, a bucket
//! metadata change the drives cannot take, sessions without an expiry, and the site that cannot be reached to tell.
use super::world_tests::peer::Call;
use super::world_tests::*;
use crate::{RemoteTargetHealth as _, admin_types};
use base64::Engine as _;
use s3lite_time::Timestamp;

const BUCKET: &str = "photos";
const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + secs, 0)
}

fn encoded(text: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(text))
}

/// A site grouped with a peer that holds the bucket `photos`, made at 100 and stored with the drives.
async fn with_bucket() -> (World, std::sync::Arc<super::world_tests::peer::PeerState>) {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, at(100));
    let mut metadata = crate::new_bucket_metadata(BUCKET);
    metadata.created = at(100);
    world.store_bucket_file(&metadata);
    (world, peer)
}

fn stored_cors(world: &World) -> Vec<u8> {
    world.meta.metadata.lock().unwrap().get(BUCKET).map(|metadata| metadata.cors_config_xml.clone()).unwrap_or_default()
}

fn saves(world: &World) -> usize {
    world.meta.writes().into_iter().filter(|write| matches!(write, Write::Saved { .. })).count()
}

#[tokio::test]
async fn a_cors_configuration_a_peer_sends_is_stored_once_and_a_stale_one_is_ignored() {
    let (world, _peer) = with_bucket().await;
    let site = &world.site;
    site.peer_bucket_cors_config_handler(BUCKET, encoded(CORS), at(500)).await.unwrap();
    assert_eq!(stored_cors(&world), CORS.as_bytes());
    assert_eq!(saves(&world), 1);

    // the same configuration again, and an older one, change nothing
    site.peer_bucket_cors_config_handler(BUCKET, encoded(CORS), at(500)).await.unwrap();
    site.peer_bucket_cors_config_handler(BUCKET, encoded("<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>PUT</AllowedMethod></CORSRule></CORSConfiguration>"), at(400)).await.unwrap();
    assert_eq!((saves(&world), stored_cors(&world)), (1, CORS.as_bytes().to_vec()));

    // an event from before the bucket was made belongs to an older bucket of that name
    site.peer_bucket_cors_config_handler(BUCKET, None, at(50)).await.unwrap();
    assert_eq!(saves(&world), 1);

    // no configuration at all, newer: the stored one is removed
    site.peer_bucket_cors_config_handler(BUCKET, None, at(900)).await.unwrap();
    assert_eq!((saves(&world), stored_cors(&world)), (2, Vec::new()));
}

#[tokio::test]
async fn a_cors_configuration_that_is_empty_invalid_or_unordered_is_refused() {
    let (world, _peer) = with_bucket().await;
    let site = &world.site;
    let refused = |error: anyhow::Error| error.to_string();
    assert!(refused(site.peer_bucket_cors_config_handler(BUCKET, Some(String::new()), at(500)).await.unwrap_err()).contains("invalid CORS replication payload"));
    assert!(refused(site.peer_bucket_cors_config_handler(BUCKET, encoded("<CORSConfiguration/>"), at(500)).await.unwrap_err()).contains("at least one rule"), "a configuration without a rule is not valid");
    assert!(site.peer_bucket_cors_config_handler(BUCKET, Some("%%% not base64".into()), at(500)).await.is_err());
    assert!(site.peer_bucket_cors_config_handler("", encoded(CORS), at(500)).await.is_err(), "the bucket is named");
    assert!(site.peer_bucket_cors_config_handler(BUCKET, encoded(CORS), Timestamp::default()).await.is_err(), "the change is ordered");
    assert_eq!(saves(&world), 0);
}

#[tokio::test]
async fn a_cors_item_goes_to_the_cors_handler_and_the_local_change_is_stamped_and_stored() {
    let (world, _peer) = with_bucket().await;
    let item = admin_types::SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG.into(), bucket: BUCKET.into(), cors: encoded(CORS), updated_at: at(500), ..Default::default() };
    world.site.peer_replicate_bucket_item(item).await.unwrap();
    assert_eq!(stored_cors(&world), CORS.as_bytes());

    let stamped = super::cors_replication::update_local_bucket_cors_metadata(world.site.deps(), &world.layer, BUCKET, Some(b"<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>PUT</AllowedMethod></CORSRule></CORSConfiguration>".to_vec())).await.unwrap();
    assert!(stamped > at(500), "a local change is stamped after the configuration it replaces");
    assert!(String::from_utf8(stored_cors(&world)).unwrap().contains("PUT"));
    assert_eq!(saves(&world), 2);
}

#[tokio::test]
async fn a_metadata_change_the_drives_cannot_take_is_refused() {
    let (world, _peer) = with_bucket().await;
    let site = &world.site;
    let item = |tags: &str| admin_types::SRBucketMeta { type_: "bucket-metadata".into(), bucket: BUCKET.into(), tags: encoded(tags), updated_at: at(500), ..Default::default() };

    world.objects.fail("lock");
    assert!(site.peer_bucket_metadata_update_handler(item("<Tagging/>")).await.is_err(), "the lock of the metadata is not granted");
    assert!(site.peer_bucket_cors_config_handler(BUCKET, encoded(CORS), at(500)).await.is_err(), "nor is it for the CORS change");
    world.objects.heal("lock");

    world.objects.fail_reads(true);
    assert!(site.peer_bucket_metadata_update_handler(item("<Tagging/>")).await.is_err(), "the stored metadata cannot be read");
    world.objects.fail_reads(false);

    // metadata written before the creation time was kept in it: the time has to be asked of the layer
    world.objects.add_bucket("fresh", at(100));
    world.store_bucket_file(&crate::new_bucket_metadata("fresh"));
    world.objects.fail("get_bucket_info");
    let mut fresh = item("<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>");
    fresh.bucket = "fresh".into();
    let refused = site.peer_bucket_metadata_update_handler(fresh).await.unwrap_err();
    assert!(refused.to_string().contains("drive is faulty"), "{refused}");
    world.objects.heal("get_bucket_info");
    assert_eq!(saves(&world), 0);
}

#[tokio::test]
async fn a_cors_only_metadata_change_is_saved_and_an_unnamed_bucket_is_refused() {
    let (world, _peer) = with_bucket().await;
    let site = &world.site;
    let cors_only = admin_types::SRBucketMeta { type_: "bucket-metadata".into(), bucket: BUCKET.into(), cors: encoded(CORS), updated_at: at(500), ..Default::default() };
    site.peer_bucket_metadata_update_handler(cors_only.clone()).await.unwrap();
    assert_eq!((saves(&world), stored_cors(&world)), (1, CORS.as_bytes().to_vec()));
    // a payload that decodes but is no CORS configuration is refused before anything is read or saved
    let invalid = admin_types::SRBucketMeta { cors: encoded("<CORSConfiguration><CORSRule/></CORSConfiguration>"), updated_at: at(600), ..cors_only.clone() };
    let refused = site.peer_bucket_metadata_update_handler(invalid).await.unwrap_err();
    assert!(refused.to_string().contains("invalid CORS replication payload"), "{refused}");
    assert_eq!((saves(&world), stored_cors(&world)), (1, CORS.as_bytes().to_vec()), "the stored configuration is as it was");
    let mut unnamed = cors_only;
    unnamed.bucket = String::new();
    assert!(site.peer_bucket_metadata_update_handler(unnamed).await.is_err());
}

#[tokio::test]
async fn expiry_rules_without_a_time_are_applied_even_where_the_site_holds_newer_ones() {
    let (world, _peer) = with_bucket().await;
    let mut newer = crate::internal::bucket::lifecycle::Lifecycle::default();
    newer.expiry_updated_at = Some(at(900));
    *world.meta.lifecycle.lock().unwrap() = Some((newer, at(900)));
    let rules = encoded("<LifecycleConfiguration/>");
    world.site.peer_bucket_lc_config_handler(BUCKET, rules.clone(), Timestamp::default()).await.unwrap();
    assert!(world.meta.writes().contains(&Write::ExpiryRules { bucket: BUCKET.into(), rules: rules.clone(), at: Timestamp::default() }), "{:?}", world.meta.writes());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_whose_expiry_is_missing_or_cannot_be_read_is_refused() {
    let (world, _peer) = world_with_peer().await;
    let secret = crate::get_token_signing_key(&crate::AuthCtx::of(world.app)).unwrap();
    let send = |exp: Option<serde_json::Value>| {
        let mut claims = serde_json::Map::new();
        claims.insert("sub".into(), serde_json::json!("alice"));
        if let Some(exp) = exp {
            claims.insert("exp".into(), exp);
        }
        // a token signed with the key of the cluster but carrying whatever expiry the signer put in it
        let token = crate::internal::auth::jwt_sign_with_access_key("signer-access-key", &mut claims, &secret);
        let change = admin_types::SRSTSCredential { access_key: "signer-access-key".into(), secret_key: "signer-secret-key".into(), session_token: token, parent_user: "alice".into(), parent_policy_mapping: String::new() };
        let site = world.site.clone();
        async move { site.peer_sts_acc_handler(Some(change), Timestamp::now() + chrono::Duration::hours(1)).await }
    };
    let error = send(Some(serde_json::json!("soon"))).await.unwrap_err();
    assert!(error.to_string().contains("Expiry claim was not found"), "{error}");
    let error = send(None).await.unwrap_err();
    assert!(error.to_string().contains("unable to save STS credential"), "a session that never expires is not a temporary credential: {error}");
}

#[tokio::test]
async fn the_bucket_changes_reach_the_peers_that_can_be_reached() {
    let (world, peer) = world_with_peer().await;
    let item = admin_types::SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_TAGS.into(), bucket: BUCKET.into(), tags: encoded("<Tagging/>"), updated_at: at(500), ..Default::default() };
    world.site.bucket_meta_hook(item.clone()).await.unwrap();
    assert_eq!(peer.calls().into_iter().filter(|call| matches!(call, Call::BucketMeta(sent) if *sent == item)).count(), 1);

    let endpoint = url::Url::parse(&world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint).unwrap();
    world.targets.mark_offline(&endpoint);
    let error = world.site.bucket_meta_hook(item).await.unwrap_err();
    assert!(error.to_string().contains("offline"), "{error}");
    assert_eq!(peer.calls().into_iter().filter(|call| matches!(call, Call::BucketMeta(_))).count(), 1, "no client reaches an offline peer");
}

#[tokio::test]
async fn a_create_is_stale_when_the_deletion_of_the_bucket_is_newer() {
    let world = World::new().await;
    world.objects.add_deleted_bucket("gone", Timestamp::default(), at(400));
    let stale = super::equal_site::check_bucket_create_not_stale(&world.layer, "gone", at(300)).await.unwrap_err();
    assert_eq!(stale.to_string(), crate::ERR_SR_STALE_BUCKET_CREATE.to_string());
    super::equal_site::check_bucket_create_not_stale(&world.layer, "gone", at(500)).await.unwrap();
    super::equal_site::check_bucket_create_not_stale(&world.layer, "never-made", at(300)).await.unwrap();

    world.objects.fail("get_bucket_info");
    let unreadable = super::equal_site::check_bucket_create_not_stale(&world.layer, "gone", at(500)).await.unwrap_err();
    assert!(unreadable.to_string().to_lowercase().contains("disk") || unreadable.to_string().to_lowercase().contains("faulty"), "{unreadable}");
}
