//! What the handlers of a peer do with payloads that are no documents, with a bucket whose metadata is locked or missing, with
//! a session token that carries no expiry, and what the healing of the site state makes of a peer that refuses it.
use crate::fixture::{Linked, linked, make_bucket, system};
use crate::status_info::{ahead, id_of};
use base64::Engine;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, PeerInfo, SRBucketMeta, SRSTSCredential, SRStateInfo};
use s3lite_services::cmd::{SrStatusInfo, lock_bucket_metadata};
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;
use std::sync::atomic::Ordering;
use tonic::Status;

const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";

fn encoded(document: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(document))
}

#[tokio::test(flavor = "multi_thread")]
async fn payloads_that_are_no_base64_are_refused_by_every_handler() {
    let Linked { first, second: _second, .. } = linked("cov-third-payloads").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let (sys, now) = (system(&first), ahead(30));
    let broken = Some("***".to_string());
    assert!(sys.peer_bucket_versioning_handler("photos", broken.clone(), now).await.is_err());
    assert!(sys.peer_bucket_object_lock_config_handler("photos", broken.clone(), now).await.is_err());
    assert!(sys.peer_bucket_sse_config_handler("photos", broken.clone(), now).await.is_err());
    assert!(sys.peer_bucket_tagging_handler("photos", broken.clone(), now).await.is_err());
    for type_ in [admin_types::SR_BUCKET_META_TYPE_TAGS, admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG, admin_types::SR_BUCKET_META_TYPE_SSE_CONFIG] {
        let item = SRBucketMeta { type_: type_.to_string(), bucket: "photos".into(), tags: broken.clone(), versioning: broken.clone(), sse_config: broken.clone(), updated_at: now, ..Default::default() };
        assert!(sys.peer_bucket_metadata_update_handler(item).await.is_err(), "{type_}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_without_an_object_layer_refuses_the_bucket_events_of_its_peers() {
    let Linked { first, second: _second, .. } = linked("cov-third-no-objects").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let sys = system(&first);
    *first.server.app.infra.objects.write() = None;
    let item = SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_TAGS.to_string(), bucket: "photos".into(), tags: encoded(TAGS), updated_at: ahead(30), ..Default::default() };
    assert!(sys.peer_bucket_metadata_update_handler(item).await.is_err());
    assert!(sys.peer_bucket_cors_config_handler("photos", encoded(CORS), ahead(30)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_whose_metadata_is_locked_by_someone_else_refuses_its_changes_in_time() {
    let Linked { first, second: _second, .. } = linked("cov-third-locked").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let sys = system(&first);
    first.server.app.infra.operation_timeout.timeout.store(200_000_000, Ordering::SeqCst);
    let (_ctx, unlock) = lock_bucket_metadata(first.server.app, &Ctx::background(), &first.server.objects(), "photos").await.expect("the lock is free");
    let item = SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_TAGS.to_string(), bucket: "photos".into(), tags: encoded(TAGS), updated_at: ahead(30), ..Default::default() };
    assert!(sys.peer_bucket_metadata_update_handler(item).await.is_err());
    let options = MakeBucketOptions { versioning_enabled: true, created_at: Timestamp::now(), ..Default::default() };
    assert!(sys.peer_bucket_make_with_versioning_handler("photos", options).await.is_err());
    assert!(sys.peer_bucket_cors_config_handler("photos", encoded(CORS), ahead(30)).await.is_err());
    let objects = first.server.objects();
    let cors = s3lite_services::cmd::update_local_bucket_cors_metadata(s3lite_services::cmd::SrDeps::of(first.server.app), &objects, "photos", Some(CORS.as_bytes().to_vec()));
    assert!(cors.await.is_err());
    unlock();
}

/// A site whose session tokens are checked: the token of the parent without an expiry.
async fn token_without_expiry(site: &SiteNode) -> SRSTSCredential {
    let (replicator, _) = site.server.app.iam.iam_sys.check_key(&Ctx::background(), "site-replicator-0").await.unwrap();
    let mut claims = serde_json::Map::new();
    claims.insert("parent".to_string(), serde_json::json!("alice"));
    let credentials = s3lite_services::internal::auth::get_new_credentials_with_metadata(&mut claims, &replicator.credentials.secret_key).unwrap();
    SRSTSCredential { access_key: credentials.access_key, secret_key: credentials.secret_key, session_token: credentials.session_token, parent_user: "alice".into(), parent_policy_mapping: String::new() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_token_without_an_expiry_is_refused_and_a_site_without_its_replicator_cannot_check_one() {
    let Linked { first, second: _second, .. } = linked("cov-third-token").await;
    let sys = system(&first);
    let credential = token_without_expiry(&first).await;
    assert!(sys.peer_sts_acc_handler(Some(credential.clone()), Timestamp::now()).await.is_err(), "no expiry in the claims");
    first.server.app.iam.iam_sys.delete_service_account(&Ctx::background(), "site-replicator-0", true).await.expect("deleted");
    assert!(sys.peer_sts_acc_handler(Some(credential), Timestamp::now()).await.is_err(), "no replicator to sign with");
}

fn state_of(site: &SiteNode, other: &SiteNode, ilm: bool, updated_at: Timestamp) -> SRStateInfo {
    let peer = |site: &SiteNode, name: &str| PeerInfo { name: name.into(), deployment_id: id_of(site), endpoint: site.endpoint(), replicate_ilm_expiry: ilm, ..Default::default() };
    SRStateInfo { name: "state".into(), peers: [(id_of(site), peer(site, "site-a")), (id_of(other), peer(other, "site-b"))].into_iter().collect(), updated_at, api_version: String::new() }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_state_of_the_site_that_changed_last_is_healed_to_the_peers_and_a_peer_that_refuses_it_is_named() {
    let Linked { first, second, .. } = linked("cov-third-state").await;
    let (sys, objects) = (system(&first), first.server.objects());
    let mut info = SrStatusInfo::default();
    info.sites.insert(id_of(&first), PeerInfo { name: "site-a".into(), deployment_id: id_of(&first), ..Default::default() });
    info.sites.insert(id_of(&second), PeerInfo { name: "site-b".into(), deployment_id: id_of(&second), ..Default::default() });
    info.peer_states.insert(id_of(&first), state_of(&first, &second, true, ahead(60)));
    info.peer_states.insert(id_of(&second), state_of(&first, &second, false, ahead(10)));
    sys.heal_ilm_expiry_config(&objects, &info).await.expect("the peer is healed");
    second.faults.fail("edit_state", Status::unavailable("busy"));
    sys.heal_ilm_expiry_config(&objects, &info).await.expect("the failure is logged");
    // the latest state is the one of the peer, and this site is the one that differs: it is not healed by itself
    info.peer_states.insert(id_of(&second), state_of(&first, &second, false, ahead(100)));
    sys.heal_ilm_expiry_config(&objects, &info).await.expect("this site is skipped");
    first.server.app.repl.bucket_target_sys.mark_offline(&url::Url::parse(&second.endpoint()).unwrap());
    info.peer_states.insert(id_of(&second), state_of(&first, &second, false, ahead(5)));
    let _ = sys.heal_ilm_expiry_config(&objects, &info).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_healing_of_the_buckets_is_asked_for_through_the_port_of_the_site() {
    use s3lite_services::cmd::SiteReplicationHealing;
    let Linked { first, second: _second, .. } = linked("cov-third-port").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    SiteReplicationHealing::heal_buckets(system(&first), &first.server.objects()).await.expect("healed");
}
