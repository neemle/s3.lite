//! The handlers a site runs for the changes of its peers, on a site whose drives lost the write quorum and on events that
//! name no bucket, a ghost bucket or a document that is no document.
use crate::fixture::{Linked, linked, lose_write_quorum, make_bucket, system};
use base64::Engine;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, BucketQuota, QuotaType, SRBucketMeta};
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;

const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";
const VERSIONING: &str = "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";
const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
const EXPIRY: &str = "<LifecycleConfiguration><Rule><ID>expire-old</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";

fn encoded(document: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(document))
}

fn later(secs: i64) -> Timestamp {
    Timestamp::from_unix(Timestamp::now().unix() + secs, 0).unwrap()
}

async fn pair(tag: &str) -> (SiteNode, SiteNode) {
    let Linked { first, second, .. } = linked(tag).await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    (first, second)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_cannot_write_refuses_every_configuration_a_peer_sends() {
    let (_first, second) = pair("cov-peer-nowrite").await;
    lose_write_quorum(&second);
    let sys = system(&second);
    let now = later(10);
    assert!(sys.peer_bucket_versioning_handler("photos", encoded(VERSIONING), now).await.is_err());
    assert!(sys.peer_bucket_tagging_handler("photos", encoded(TAGS), now).await.is_err());
    assert!(sys.peer_bucket_object_lock_config_handler("photos", encoded("<ObjectLockConfiguration/>"), now).await.is_err());
    assert!(sys.peer_bucket_sse_config_handler("photos", encoded("<ServerSideEncryptionConfiguration/>"), now).await.is_err());
    let quota = BucketQuota { size: 1000, type_: QuotaType::from("hard".to_string()), ..Default::default() };
    assert!(sys.peer_bucket_quota_config_handler("photos", Some(quota), now).await.is_err());
    assert!(sys.peer_bucket_cors_config_handler("photos", encoded(CORS), now).await.is_err());
    assert!(sys.peer_bucket_lc_config_handler("photos", encoded(EXPIRY), now).await.is_err());
    assert!(sys.peer_bucket_lc_config_handler("photos", None, now).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_cannot_write_cannot_make_or_delete_a_bucket_for_a_peer() {
    let (_first, second) = pair("cov-peer-nowrite-bucket").await;
    lose_write_quorum(&second);
    let sys = system(&second);
    let options = MakeBucketOptions { versioning_enabled: true, lock_enabled: true, created_at: later(-100), ..Default::default() };
    assert!(sys.peer_bucket_make_with_versioning_handler("photos", options.clone()).await.is_err(), "the bucket exists, its metadata cannot be saved");
    let _ = sys.peer_bucket_make_with_versioning_handler("fresh", options).await;
    assert!(sys.peer_bucket_delete_handler("photos", Default::default()).await.is_err());
    let item = SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_TAGS.to_string(), bucket: "photos".into(), tags: encoded(TAGS), updated_at: later(10), ..Default::default() };
    assert!(sys.peer_bucket_metadata_update_handler(item).await.is_err(), "the merged metadata cannot be saved");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_for_a_bucket_that_does_not_exist_is_refused_with_its_reason() {
    let (_first, second) = pair("cov-peer-ghost").await;
    let sys = system(&second);
    let ghost = SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_TAGS.to_string(), bucket: "ghost".into(), tags: encoded(TAGS), updated_at: later(10), ..Default::default() };
    assert!(sys.peer_bucket_metadata_update_handler(ghost).await.is_err(), "the creation time of a bucket that is not there is unknown");
    assert!(sys.peer_bucket_versioning_handler("ghost", encoded(VERSIONING), later(10)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cors_payload_that_is_no_document_is_refused_before_anything_is_locked() {
    let (_first, second) = pair("cov-peer-cors-refused").await;
    let sys = system(&second);
    let item = |cors: Option<String>, bucket: &str| SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG.to_string(), bucket: bucket.into(), cors, updated_at: later(10), ..Default::default() };
    assert!(sys.peer_bucket_metadata_update_handler(item(Some("***".into()), "photos")).await.is_err(), "not base64");
    assert!(sys.peer_bucket_metadata_update_handler(item(encoded("<nope"), "photos")).await.is_err(), "not a CORS document");
    assert!(sys.peer_bucket_metadata_update_handler(item(encoded(CORS), "")).await.is_err(), "no bucket");
    assert!(sys.peer_bucket_cors_config_handler("", encoded(CORS), later(10)).await.is_err());
    assert!(sys.peer_bucket_cors_config_handler("photos", Some("***".into()), later(10)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expiry_configuration_that_is_older_than_the_local_one_changes_nothing() {
    let (_first, second) = pair("cov-peer-lc-older").await;
    let sys = system(&second);
    sys.peer_bucket_lc_config_handler("photos", encoded(EXPIRY), later(1_000)).await.expect("stored");
    sys.peer_bucket_lc_config_handler("photos", None, later(10)).await.expect("the local one is newer: the delete is skipped");
    let (lifecycle, _) = s3lite_services::cmd::concrete_bucket_metadata_sys(&second.server.app.buckets.bucket_metadata_sys).get_lifecycle_config("photos").await.expect("still there");
    assert_eq!(lifecycle.rules[0].id, "expire-old");
}
