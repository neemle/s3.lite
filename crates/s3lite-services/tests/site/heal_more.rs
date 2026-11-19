//! More of the healing loop: expiry rules, CORS, policy mappings, session credentials, deleted buckets and failing peers.
use crate::fixture::{Linked, linked, make_bucket, rpc, system};
use crate::heal_support::{has_bucket, heal_until};
use base64::Engine;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_ports::cmd::ObjectLayer;
use s3lite_services::admin_types::{self, AddOrUpdateUserReq, PeerInfo, SRBucketMeta, SREditOptions};
use s3lite_sitepb::pb;
use s3lite_services::cmd::{SrDeps, update_local_bucket_cors_metadata};
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;

const EXPIRY: &str = "<LifecycleConfiguration><Rule><ID>expire-old</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
const CORS: &[u8] = b"<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

async fn enable_expiry_replication(first: &SiteNode) {
    let on = SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    assert!(system(first).edit_peer_cluster(&first.server.app.repl, PeerInfo::default(), on).await.unwrap().success);
}

async fn set_expiry(site: &SiteNode, rule: &str, secs_ahead: i64) {
    let encoded = base64::engine::general_purpose::STANDARD.encode(rule);
    let at = Timestamp::now() + chrono::Duration::seconds(secs_ahead);
    let item = SRBucketMeta { type_: admin_types::SR_BUCKET_META_LC_CONFIG.to_string(), bucket: "photos".to_string(), expiry_lc_config: Some(encoded), updated_at: at, ..Default::default() };
    rpc(site).replicate_bucket_meta(pb::Document { json: serde_json::to_vec(&item).unwrap().into() }).await.unwrap();
}

async fn has_rule(site: &SiteNode, id: &str) -> bool {
    site.server.app.buckets.bucket_metadata_sys.get_lifecycle_config("photos").await.is_ok_and(|(config, _)| config.rules.iter().any(|rule| rule.id == id))
}

#[tokio::test(flavor = "multi_thread")]
async fn expiry_rules_of_the_site_with_the_latest_change_reach_the_other_site() {
    let Linked { first, second, .. } = linked("heal-expiry").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    enable_expiry_replication(&first).await;
    set_expiry(&first, EXPIRY, 100).await;
    heal_until(&first, "rule on the peer", || has_rule(&second, "expire-old")).await;
    let newer = EXPIRY.replace("expire-old", "expire-newer");
    set_expiry(&second, &newer, 200).await;
    heal_until(&first, "rule from the peer", || has_rule(&first, "expire-newer")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cors_of_the_site_with_the_latest_change_reaches_the_other_site() {
    let Linked { first, second, .. } = linked("heal-cors").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    update_local_bucket_cors_metadata(SrDeps::of(first.server.app), &first.server.objects(), "photos", Some(CORS.to_vec())).await.unwrap();
    heal_until(&first, "cors on the peer", || async { second.server.app.buckets.bucket_metadata_sys.get_cors_config_xml("photos").await.is_ok_and(|(xml, _)| !xml.is_empty()) }).await;
    let other = String::from_utf8_lossy(CORS).replace("https://example.com", "https://newer.example.com").into_bytes();
    update_local_bucket_cors_metadata(SrDeps::of(second.server.app), &second.server.objects(), "photos", Some(other)).await.unwrap();
    heal_until(&first, "cors from the peer", || async { first.server.app.buckets.bucket_metadata_sys.get_cors_config_xml("photos").await.is_ok_and(|(xml, _)| String::from_utf8_lossy(&xml).contains("newer.example.com")) }).await;
}

async fn session_credentials(site: &SiteNode, parent: &str) -> s3lite_services::internal::auth::Credentials {
    let ctx = Ctx::background();
    let (replicator, _) = site.server.app.iam.iam_sys.check_key(&ctx, "site-replicator-0").await.unwrap();
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!(Timestamp::now().unix() + 3_600));
    claims.insert("parent".to_string(), serde_json::json!(parent));
    let mut credentials = s3lite_services::internal::auth::get_new_credentials_with_metadata(&mut claims, &replicator.credentials.secret_key).unwrap();
    credentials.parent_user = parent.to_string();
    credentials
}

#[tokio::test(flavor = "multi_thread")]
async fn session_credentials_the_peer_misses_are_pushed_to_it() {
    let Linked { first, second, .. } = linked("heal-sts").await;
    let ctx = Ctx::background();
    let request = AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), status: "enabled".to_string().into(), ..Default::default() };
    first.server.app.iam.iam_sys.create_user(&ctx, "alice-key", request).await.unwrap();
    let with_parent = session_credentials(&first, "alice-key").await;
    first.server.app.iam.iam_sys.set_temp_user(&ctx, &with_parent.access_key, with_parent.clone(), "").await.unwrap();
    let virtual_parent = session_credentials(&first, "ldap-user").await;
    first.server.app.iam.iam_sys.set_temp_user(&ctx, &virtual_parent.access_key, virtual_parent.clone(), "").await.unwrap();
    let other = &second.server.app.iam.iam_sys;
    heal_until(&first, "session credentials on the peer", || async {
        other.get_temporary_account(&Ctx::background(), &with_parent.access_key).await.is_ok() && other.get_temporary_account(&Ctx::background(), &virtual_parent.access_key).await.is_ok()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_the_bucket_is_tried_again_by_every_refresh() {
    let Linked { first, second, .. } = linked("heal-refused").await;
    first.server.objects().make_bucket(&Ctx::background(), "photos", MakeBucketOptions::default()).await.unwrap();
    second.faults.fail("bucket_op", tonic::Status::unavailable("busy"));
    let counted = || async { second.faults.count("bucket_op") >= 2 };
    heal_until(&first, "the refusals", counted).await;
    assert!(!has_bucket(&second, "photos").await);
    second.faults.heal();
    heal_until(&first, "bucket on the peer", || has_bucket(&second, "photos")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_state_of_the_expiry_replication_is_healed_on_a_peer_that_missed_the_edit() {
    let Linked { first, second, .. } = linked("heal-state").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    second.faults.fail("edit_peer", tonic::Status::unavailable("busy"));
    enable_expiry_replication(&first).await;
    assert!(system(&second).get_cluster_info().await.unwrap().sites.iter().all(|peer| !peer.replicate_ilm_expiry));
    second.faults.heal();
    heal_until(&first, "state on the peer", || async { system(&second).get_cluster_info().await.unwrap().sites.iter().all(|peer| peer.replicate_ilm_expiry) }).await;
}
