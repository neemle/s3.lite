//! Bucket configurations changed on one site arrive on the other through the bucket metadata hook.
use std::sync::Arc;
use crate::fixture::{Linked, linked, make_bucket, rpc, system};
use base64::Engine;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, SRBucketMeta};
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_sitepb::pb;
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;

const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";
const SSE: &str = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
const EXPIRY: &str = "<LifecycleConfiguration><Rule><ID>expire-old</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
const POLICY: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;

fn encoded(document: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(document))
}

fn meta(type_: &str, bucket: &str) -> SRBucketMeta {
    SRBucketMeta { type_: type_.to_string(), bucket: bucket.to_string(), updated_at: Timestamp::now(), ..Default::default() }
}

async fn send(site: &SiteNode, item: SRBucketMeta) -> Result<tonic::Response<pb::Empty>, tonic::Status> {
    rpc(site).replicate_bucket_meta(pb::Document { json: serde_json::to_vec(&item).unwrap().into() }).await
}

async fn pair(tag: &str) -> (SiteNode, SiteNode) {
    let Linked { first, second, .. } = linked(tag).await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    (first, second)
}

async fn cors_xml(site: &SiteNode) -> Option<String> {
    let (xml, _) = site.server.app.buckets.bucket_metadata_sys.get_cors_config_xml("photos").await.ok()?;
    Some(String::from_utf8(xml).unwrap()).filter(|document| !document.is_empty())
}

fn metadata(site: &SiteNode) -> Arc<s3lite_services::cmd::BucketMetadataSys> {
    s3lite_services::cmd::concrete_bucket_metadata_sys(&site.server.app.buckets.bucket_metadata_sys)
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_are_set_and_removed_on_the_peer() {
    let (first, second) = pair("meta-tags").await;
    let set = SRBucketMeta { tags: encoded(TAGS), ..meta(admin_types::SR_BUCKET_META_TYPE_TAGS, "photos") };
    system(&first).bucket_meta_hook(set).await.unwrap();
    let (tags, _) = metadata(&second).get_tagging_config("photos").await.unwrap();
    assert_eq!(tags.string(), "team=blue");
    system(&first).bucket_meta_hook(meta(admin_types::SR_BUCKET_META_TYPE_TAGS, "photos")).await.unwrap();
    assert!(metadata(&second).get_tagging_config("photos").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sse_configuration_reaches_the_peer() {
    let (first, second) = pair("meta-sse").await;
    let item = SRBucketMeta { sse_config: encoded(SSE), ..meta(admin_types::SR_BUCKET_META_TYPE_SSE_CONFIG, "photos") };
    system(&first).bucket_meta_hook(item).await.unwrap();
    assert!(metadata(&second).get_sse_config("photos").await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_policy_is_set_and_removed_on_the_peer() {
    let (first, second) = pair("meta-policy").await;
    let item = SRBucketMeta { policy: POLICY.as_bytes().to_vec(), ..meta(admin_types::SR_BUCKET_META_TYPE_POLICY, "photos") };
    system(&first).bucket_meta_hook(item).await.unwrap();
    assert!(metadata(&second).get_bucket_policy("photos").await.is_ok());
    system(&first).bucket_meta_hook(meta(admin_types::SR_BUCKET_META_TYPE_POLICY, "photos")).await.unwrap();
    assert!(metadata(&second).get_bucket_policy("photos").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_quota_is_set_and_removed_on_the_peer() {
    let (first, second) = pair("meta-quota").await;
    let item = SRBucketMeta { quota: br#"{"quota":1048576,"quotatype":"hard"}"#.to_vec(), ..meta(admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG, "photos") };
    system(&first).bucket_meta_hook(item).await.unwrap();
    let (quota, _) = metadata(&second).get_quota_config(&Ctx::background(), "photos").await.unwrap();
    assert_eq!(quota.unwrap().quota, 1_048_576);
    system(&first).bucket_meta_hook(meta(admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG, "photos")).await.unwrap();
    let (cleared, _) = metadata(&second).get_quota_config(&Ctx::background(), "photos").await.unwrap();
    assert_eq!(cleared.map_or(0, |quota| quota.quota), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cors_configuration_reaches_the_peer() {
    let (first, second) = pair("meta-cors").await;
    let item = SRBucketMeta { cors: encoded(CORS), ..meta(admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG, "photos") };
    system(&first).bucket_meta_hook(item).await.unwrap();
    let (xml, _) = metadata(&second).get_cors_config_xml("photos").await.unwrap();
    assert!(String::from_utf8(xml).unwrap().contains("https://example.com"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_expiry_rules_reach_the_peer() {
    let (first, second) = pair("meta-expiry").await;
    let item = SRBucketMeta { expiry_lc_config: encoded(EXPIRY), ..meta(admin_types::SR_BUCKET_META_LC_CONFIG, "photos") };
    system(&first).bucket_meta_hook(item).await.unwrap();
    let (lifecycle, _) = metadata(&second).get_lifecycle_config("photos").await.unwrap();
    assert_eq!(lifecycle.rules[0].id, "expire-old");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_refuses_what_it_cannot_apply() {
    let (_, second) = pair("meta-refused").await;
    let no_bucket = send(&second, meta(admin_types::SR_BUCKET_META_TYPE_TAGS, "")).await.unwrap_err();
    assert_eq!(no_bucket.code(), tonic::Code::InvalidArgument);
    let bad_base64 = SRBucketMeta { tags: Some("not base64!".to_string()), ..meta(admin_types::SR_BUCKET_META_TYPE_TAGS, "photos") };
    assert!(send(&second, bad_base64).await.is_err());
    let bad_policy = SRBucketMeta { policy: b"[]".to_vec(), ..meta(admin_types::SR_BUCKET_META_TYPE_POLICY, "photos") };
    assert!(send(&second, bad_policy).await.is_err());
    let broken = rpc(&second).replicate_bucket_meta(pb::Document { json: b"[".to_vec().into() }).await.unwrap_err();
    assert_eq!(broken.code(), tonic::Code::InvalidArgument);
}

const VERSIONING: &str = "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";
const LOCK: &str = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>";

fn at(secs: i64) -> Timestamp {
    Timestamp::from_unix(secs, 0).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_item_can_carry_several_configurations_at_once() {
    let (_first, second) = pair("meta-bulk").await;
    let bulk = SRBucketMeta {
        policy: POLICY.as_bytes().to_vec(),
        quota: br#"{"quota":2048,"quotatype":"hard"}"#.to_vec(),
        tags: encoded(TAGS),
        sse_config: encoded(SSE),
        cors: encoded(CORS),
        ..meta("", "photos")
    };
    send(&second, bulk.clone()).await.unwrap();
    assert!(metadata(&second).get_tagging_config("photos").await.is_ok());
    assert!(metadata(&second).get_bucket_policy("photos").await.is_ok());
    assert!(metadata(&second).get_sse_config("photos").await.is_ok());
    assert!(metadata(&second).get_cors_config_xml("photos").await.is_ok_and(|(xml, _)| !xml.is_empty()));
    let (quota, _) = metadata(&second).get_quota_config(&Ctx::background(), "photos").await.unwrap();
    assert_eq!(quota.unwrap().quota, 2048);
    send(&second, bulk).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_older_than_the_bucket_changes_nothing() {
    let (_first, second) = pair("meta-old").await;
    let old = SRBucketMeta { tags: encoded(TAGS), cors: encoded(CORS), updated_at: at(1_000), ..meta("", "photos") };
    send(&second, old.clone()).await.unwrap();
    assert!(metadata(&second).get_tagging_config("photos").await.is_err());
    assert!(cors_xml(&second).await.is_none());
    let typed = SRBucketMeta { cors: encoded(CORS), updated_at: at(1_000), ..meta(admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG, "photos") };
    send(&second, typed).await.unwrap();
    assert!(cors_xml(&second).await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cors_configuration_is_replaced_by_a_newer_one_and_removed_by_a_newer_tombstone() {
    let (_first, second) = pair("meta-cors-newer").await;
    let put = |secs_after: i64, document: Option<String>| SRBucketMeta { cors: document, updated_at: Timestamp::now() + chrono::Duration::seconds(secs_after), ..meta(admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG, "photos") };
    send(&second, put(10, encoded(CORS))).await.unwrap();
    let other = CORS.replace("https://example.com", "https://other.example.com");
    send(&second, put(5, encoded(&other))).await.unwrap();
    assert!(cors_xml(&second).await.unwrap().contains("https://example.com"), "the older item loses");
    send(&second, put(20, encoded(&other))).await.unwrap();
    assert!(cors_xml(&second).await.unwrap().contains("other.example.com"));
    send(&second, put(30, None)).await.unwrap();
    assert!(cors_xml(&second).await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cors_payload_that_is_not_valid_is_refused() {
    let (_first, second) = pair("meta-cors-bad").await;
    let cors = |document: Option<String>| SRBucketMeta { cors: document, ..meta(admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG, "photos") };
    for bad in [Some("%%%".to_string()), Some(String::new()), encoded("<not-cors/>"), encoded("<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin></CORSRule></CORSConfiguration>")] {
        assert!(send(&second, cors(bad.clone())).await.is_err(), "{bad:?}");
    }
    let bulk = SRBucketMeta { cors: Some("%%%".to_string()), ..meta("", "photos") };
    assert!(send(&second, bulk).await.is_err());
    let no_time = SRBucketMeta { updated_at: Timestamp::default(), ..meta("", "photos") };
    assert!(send(&second, no_time).await.is_err());
    let no_bucket_time = SRBucketMeta { updated_at: Timestamp::default(), cors: encoded(CORS), ..meta(admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG, "photos") };
    assert!(send(&second, no_bucket_time).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn versioning_and_object_lock_arrive_as_documents_of_their_own() {
    let (_first, second) = pair("meta-versioning").await;
    let versioning = SRBucketMeta { versioning: encoded(VERSIONING), ..meta(admin_types::SR_BUCKET_META_TYPE_VERSION_CONFIG, "photos") };
    send(&second, versioning).await.unwrap();
    let (config, _) = metadata(&second).get_versioning_config("photos").await.unwrap();
    assert!(config.unwrap().suspended());
    let lock = SRBucketMeta { object_lock_config: encoded(LOCK), ..meta(admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG, "photos") };
    send(&second, lock).await.unwrap();
    assert!(metadata(&second).get_object_lock_config("photos").await.unwrap().0.enabled());
    let by_tags = SRBucketMeta { tags: encoded(LOCK), ..meta(admin_types::SR_BUCKET_META_TYPE_OBJECT_LOCK_CONFIG, "photos") };
    send(&second, by_tags).await.unwrap();
    let removed = meta(admin_types::SR_BUCKET_META_LC_CONFIG, "photos");
    send(&second, removed).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_quota_that_is_not_valid_is_refused() {
    let (_first, second) = pair("meta-quota-bad").await;
    let bad = SRBucketMeta { quota: br#"{"quota":"many"}"#.to_vec(), ..meta(admin_types::SR_BUCKET_META_TYPE_QUOTA_CONFIG, "photos") };
    assert!(send(&second, bad).await.is_err());
    let bad_lifecycle = SRBucketMeta { expiry_lc_config: encoded("<not-lifecycle/>"), ..meta(admin_types::SR_BUCKET_META_LC_CONFIG, "photos") };
    assert!(send(&second, bad_lifecycle).await.is_err());
}
