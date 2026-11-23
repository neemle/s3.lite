use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::s3_client::pkg::set;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

fn is<Kind: std::error::Error + Send + Sync + 'static>(error: &Error) -> bool {
    s3lite_errkit::find::<_, Kind>(error).is_some()
}

pub(super) fn has_config_not_found(error: &Error) -> bool {
    s3lite_errkit::has(error, &ConfigError::NotFound)
}

fn bare_system() -> Arc<BucketMetadataSys> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    Arc::new(new_bucket_metadata_sys(app))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_without_configuration_answers_each_kind_with_its_own_not_found() {
    let server = server_with_bucket("bms-defaults").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();

    let (versioning, _) = sys.get_versioning_config(BUCKET).await.unwrap();
    assert!(versioning.is_some_and(|config| !config.enabled()));
    assert!(is::<BucketPolicyNotFound>(&sys.get_bucket_policy(BUCKET).await.failure()));
    assert!(is::<BucketTaggingNotFound>(&sys.get_tagging_config(BUCKET).await.failure()));
    assert!(is::<BucketObjectLockConfigNotFound>(&sys.get_object_lock_config(BUCKET).await.failure()));
    assert!(is::<BucketLifecycleNotFound>(&sys.get_lifecycle_config(BUCKET).await.failure()));
    assert!(is::<BucketSSEConfigNotFound>(&sys.get_sse_config(BUCKET).await.failure()));
    assert!(is::<BucketReplicationConfigNotFound>(&sys.get_replication_config(&ctx, BUCKET).await.failure()));
    assert!(sys.get_notification_config(BUCKET).await.unwrap().is_some());
    assert!(sys.get_quota_config(&ctx, BUCKET).await.unwrap().0.is_some());
    assert!(sys.get_bucket_targets_config(BUCKET).await.is_ok());
    sys.created_at(BUCKET).await.unwrap();
    assert!(has_config_not_found(&sys.get_cors_config_xml(BUCKET).await.failure()));
    assert!(has_config_not_found(&sys.get_resident_cors_config(BUCKET).failure()));
    assert!(sys.get_config_from_disk(&ctx, BUCKET).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_is_no_bucket_has_no_resident_metadata() {
    let server = server_with_bucket("bms-resident").await;
    let sys = metadata_sys(&server);
    let meta = server.objects().sys_dirs().meta().to_string();

    let (_, status) = sys.get_value("unknownbucket");
    assert!(has_config_not_found(&status.failure()));
    let (_, status) = sys.get_value(&meta);
    assert!(has_config_not_found(&status.failure()), "the system volume has no bucket metadata");
    sys.get_config(&ctx(), BUCKET).await.2.unwrap();
    let (metadata, status) = sys.get_value(BUCKET);
    status.unwrap();
    assert_eq!(metadata.name, BUCKET);

    // names that cannot be buckets get no CORS answer of their own
    for name in ["", "a", meta.as_str(), "UPPER", "s3.lite"] {
        assert!(has_config_not_found(&sys.get_resident_cors_config(name).failure()), "{name:?}");
    }
    // a valid name that is not resident: not known while loading, and plainly absent after the first load
    assert!(has_config_not_found(&sys.get_resident_cors_config("neverloaded").failure()));
    sys.rw_mutex.write().initialized = false;
    assert!(s3lite_errkit::has(&sys.get_resident_cors_config("neverloaded").failure(), &BucketMetadataError::BucketMetadataNotInitialized));
    sys.rw_mutex.write().initialized = true;
    sys.rw_mutex.write().load_failed.insert("neverloaded".to_string(), ());
    assert!(s3lite_errkit::has(&sys.get_resident_cors_config("neverloaded").failure(), &BucketMetadataError::BucketMetadataNotInitialized), "a bucket whose load failed has no CORS answer either");
}

/// A document of every kind of configuration: (file name, content).
fn config_documents() -> Vec<(&'static str, String)> {
    vec![
        (BUCKET_POLICY_CONFIG, POLICY_DOCUMENT.to_string()),
        (BUCKET_LIFECYCLE_CONFIG, lifecycle_document()),
        (BUCKET_SSE_CONFIG, sse_document()),
        (BUCKET_TAGGING_CONFIG, tagging_document()),
        (BUCKET_QUOTA_CONFIG_FILE, QUOTA_DOCUMENT.to_string()),
        (OBJECT_LOCK_CONFIG, lock_document()),
        (BUCKET_VERSIONING_CONFIG, versioning_document("Enabled")),
        (BUCKET_NOTIFICATION_CONFIG, format!(r#"<NotificationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"></NotificationConfiguration>"#)),
        (BUCKET_TARGETS_FILE, r#"{"Targets":[]}"#.to_string()),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_kind_of_configuration_is_stored_and_read_back() {
    let server = server_with_bucket("bms-update").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    for (file, document) in &config_documents() {
        let updated_at = sys.update(&ctx, BUCKET, file, document.clone().into_bytes()).await.unwrap_or_else(|error| panic!("{file}: {error:#}"));
        assert!(!updated_at.is_zero(), "{file}");
    }
    let (policy, policy_at) = sys.get_bucket_policy(BUCKET).await.unwrap();
    assert!(!policy.is_blank() && !policy_at.is_zero());
    assert_eq!(sys.get_tagging_config(BUCKET).await.unwrap().0.count(), 1);
    assert!(sys.get_object_lock_config(BUCKET).await.unwrap().0.enabled());
    assert!(sys.get_versioning_config(BUCKET).await.unwrap().0.unwrap().enabled());
    assert_eq!(sys.get_lifecycle_config(BUCKET).await.unwrap().0.rules.len(), 1);
    sys.get_sse_config(BUCKET).await.unwrap();
    assert_eq!(sys.get_quota_config(&ctx, BUCKET).await.unwrap().0.unwrap().quota, 1_048_576);
    assert_eq!(sys.get_bucket_targets_config(BUCKET).await.unwrap().targets.len(), 0);
    let (metadata, status) = sys.get_value(BUCKET);
    status.unwrap();
    assert!(metadata.last_update() >= metadata.policy_config_updated_at);
    assert!(metadata.versioning() && metadata.object_locking());

    // the files on the drives hold the same: a fresh read of the disk sees every document
    let from_disk = sys.get_config_from_disk(&ctx, BUCKET).await.unwrap();
    assert_eq!(from_disk.policy_config_json, POLICY_DOCUMENT.as_bytes());
    assert_eq!(from_disk.quota_config_json, QUOTA_DOCUMENT.as_bytes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_the_metadata_cannot_take_is_an_error() {
    let server = server_with_bucket("bms-refuse").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    let meta = server.objects().sys_dirs().meta().to_string();

    let unknown = sys.update(&ctx, BUCKET, "mystery.xml", b"data".to_vec()).await.failure();
    assert!(unknown.to_string().contains("Unknown bucket"), "{unknown}");
    assert!(sys.update(&ctx, &meta, BUCKET_POLICY_CONFIG, POLICY_DOCUMENT.as_bytes().to_vec()).await.is_err());
    assert!(sys.update(&ctx, BUCKET, BUCKET_POLICY_CONFIG, b"{broken".to_vec()).await.is_err());
    assert!(sys.update(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG, b"<LifecycleConfiguration>".to_vec()).await.is_err());
    assert!(sys.update(&ctx, BUCKET, BUCKET_TARGETS_FILE, b"not json".to_vec()).await.is_err());
    assert!(is::<BucketNotFound>(&sys.update(&ctx, "nosuchbucket", BUCKET_LIFECYCLE_CONFIG, lifecycle_document().into_bytes()).await.failure()));
    assert!(sys.save(&ctx, BucketMetadata { name: meta.clone(), ..Default::default() }).await.is_err());
    assert!(sys.save(&ctx, BucketMetadata { name: "nosuchbucket".into(), ..Default::default() }).await.is_err());
    // the invalid documents changed nothing
    assert!(is::<BucketPolicyNotFound>(&sys.get_bucket_policy(BUCKET).await.failure()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replicated_change_applies_only_when_it_is_newer_than_what_the_bucket_has() {
    let server = server_with_bucket("bms-ordering").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    let created = sys.created_at(BUCKET).await.unwrap();
    let after = |seconds: i64| Timestamp::now() + Duration::from_secs(seconds as u64);

    let change = |data: &str, at: Timestamp| BucketConfigChange::new(BUCKET, BUCKET_TAGGING_CONFIG, data.as_bytes().to_vec()).at_source_time(at);
    let (update, error) = sys.update_and_parse_metadata(&ctx, change(&tagging_document(), after(10))).await;
    assert!(error.is_none() && update.changed);
    assert_eq!(update.updated_at, update.meta.tagging_config_updated_at);

    // an older source time than the stored one changes nothing
    let (update, error) = sys.update_and_parse_metadata(&ctx, change(&tagging_document().replace("storage", "other"), after(5))).await;
    assert!(error.is_none() && !update.changed);
    assert_eq!(sys.get_tagging_config(BUCKET).await.unwrap().0.count(), 1);

    // an event from before the bucket existed is dropped
    let before = Timestamp::from_unix(created.unix() - 3600, 0).unwrap();
    let (update, error) = sys.update_and_parse_metadata(&ctx, change(&tagging_document(), before)).await;
    assert!(error.is_none() && !update.changed);

    // an event with a zero source time is stamped locally
    let (update, error) = sys.update_and_parse_metadata(&ctx, change(&tagging_document().replace("storage", "stamped"), Timestamp::zero())).await;
    assert!(error.is_none() && update.changed, "{error:?}");

    // the deletion of versioning, or of the object lock, is never a change
    let deletion = BucketConfigChange::new(BUCKET, BUCKET_VERSIONING_CONFIG, Vec::new());
    let (update, error) = sys.update_and_parse_metadata(&ctx, deletion).await;
    assert!(error.is_none() && !update.changed);
    assert!(sys.update_and_parse(&ctx, BucketConfigChange::new(BUCKET, OBJECT_LOCK_CONFIG, Vec::new())).await.unwrap().is_zero());

    // a document that does not parse is refused with the error
    let (_, error) = sys.update_and_parse_metadata(&ctx, change("<Tagging>", after(20))).await;
    assert!(error.is_some());
    // the same, without the parsed configurations being built
    let unparsed = BucketConfigChange::new(BUCKET, BUCKET_QUOTA_CONFIG_FILE, QUOTA_DOCUMENT.as_bytes().to_vec()).unparsed();
    sys.update_and_parse(&ctx, unparsed).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deleted_configuration_is_gone_and_the_deletion_of_an_expiry_leaves_its_time_behind() {
    let server = server_with_bucket("bms-delete").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();

    sys.update(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG, lifecycle_document().into_bytes()).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG).await.unwrap();
    assert!(is::<BucketLifecycleNotFound>(&sys.get_lifecycle_config(BUCKET).await.failure()), "only the time of the deletion remains");
    let kept = sys.get_value(BUCKET).0;
    assert!(!kept.lifecycle_config_xml.is_empty(), "the marker of the deleted expiry rules is stored");

    // a lifecycle without an expiry leaves nothing behind
    sys.update(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG, transition_only_document().into_bytes()).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG).await.unwrap();
    assert!(sys.get_value(BUCKET).0.lifecycle_config_xml.is_empty());

    sys.update(&ctx, BUCKET, BUCKET_POLICY_CONFIG, POLICY_DOCUMENT.as_bytes().to_vec()).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_POLICY_CONFIG).await.unwrap();
    assert!(is::<BucketPolicyNotFound>(&sys.get_bucket_policy(BUCKET).await.failure()));
    sys.update(&ctx, BUCKET, BUCKET_SSE_CONFIG, sse_document().into_bytes()).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_SSE_CONFIG).await.unwrap();
    assert!(is::<BucketSSEConfigNotFound>(&sys.get_sse_config(BUCKET).await.failure()));
    sys.delete(&ctx, BUCKET, BUCKET_NOTIFICATION_CONFIG).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_REPLICATION_CONFIG).await.unwrap();
}

#[test]
fn the_remains_of_a_deleted_lifecycle_are_a_marker_only_when_an_expiry_rule_went() {
    assert!(lifecycle_delete_config(b"").unwrap().is_empty());
    assert!(lifecycle_delete_config(b"<LifecycleConfiguration>").is_err());
    assert!(lifecycle_delete_config(transition_only_document().as_bytes()).unwrap().is_empty());
    let marker = lifecycle_delete_config(lifecycle_document().as_bytes()).unwrap();
    assert!(!marker.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replicated_expiry_is_merged_into_the_lifecycle_under_the_metadata_lock() {
    use base64::Engine as _;
    let server = server_with_bucket("bms-expiry").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    let meta = server.objects().sys_dirs().meta().to_string();
    let encode = |document: &str| base64::engine::general_purpose::STANDARD.encode(document.as_bytes());

    sys.update_expiry_lc_config(&ctx, BUCKET, None, Timestamp::now()).await.unwrap();
    assert!(is::<BucketLifecycleNotFound>(&sys.get_lifecycle_config(BUCKET).await.failure()));
    sys.update_expiry_lc_config(&ctx, BUCKET, Some(&encode(&lifecycle_document())), Timestamp::now()).await.unwrap();
    assert_eq!(sys.get_lifecycle_config(BUCKET).await.unwrap().0.rules.len(), 1);
    // the sender no longer has the rule: it goes
    sys.update_expiry_lc_config(&ctx, BUCKET, None, Timestamp::now()).await.unwrap();
    assert!(is::<BucketLifecycleNotFound>(&sys.get_lifecycle_config(BUCKET).await.failure()));

    assert!(sys.update_expiry_lc_config(&ctx, BUCKET, Some("not base64!"), Timestamp::now()).await.is_err());
    assert!(sys.update_expiry_lc_config(&ctx, &meta, None, Timestamp::now()).await.is_err());
    assert!(sys.update_expiry_lc_config(&ctx, "nosuchbucket", None, Timestamp::now()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_system_refuses_what_it_cannot_do_before_the_object_layer_is_there() {
    let sys = bare_system();
    let ctx = ctx();
    let not_ready = |error: Error| s3lite_errkit::has(&error, &PeerError::ServerNotInitialized);
    assert!(not_ready(sys.update(&ctx, BUCKET, BUCKET_POLICY_CONFIG, POLICY_DOCUMENT.as_bytes().to_vec()).await.failure()));
    assert!(not_ready(sys.get_bucket_policy(BUCKET).await.failure()));
    assert!(not_ready(sys.get_config_from_disk(&ctx, BUCKET).await.err().expect("an error")));
    assert!(not_ready(sys.get_notification_config(BUCKET).await.failure()));
    assert!(not_ready(sys.created_at(BUCKET).await.failure()));
    assert!(not_ready(sys.get_cors_config_xml(BUCKET).await.failure()));
    assert!(not_ready(sys.update_expiry_lc_config(&ctx, BUCKET, None, Timestamp::now()).await.failure()));
    assert!(not_ready(sys.save(&ctx, BucketMetadata { name: BUCKET.into(), ..Default::default() }).await.failure()));
    let (_, _, status) = sys.get_config(&ctx, BUCKET).await;
    assert!(not_ready(status.failure()));
    let shared = Arc::clone(&sys);
    assert!(not_ready(shared.initialize(&ctx, vec![], None).await.failure()));
    assert!(!sys.initialized());
    assert_eq!(sys.count(), 0);
}
