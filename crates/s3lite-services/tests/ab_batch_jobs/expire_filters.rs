//! The definition of a batch expire job: which versions its rules match, which definitions are refused, what the job needs
//! to be allowed to do, and how it reports its outcome.
use crate::common::{Failure, RecordingTransport, install_transport};
use s3lite_batch::batch_expire::{
    BatchExpireJobError, BatchJobExpire, BatchJobExpireFilter, BatchJobExpirePurge, ExpireObjInfo,
    MAX_BATCH_RULES, PurgedCounts, parse_tag_map,
};
use s3lite_batch::batch_handlers::BatchJobRequest;
use s3lite_batch::batch_progress::BatchCounts;
use s3lite_config::internal::config::api;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::domain::types::batch_job_common_types::{
    BatchJobKV, BatchJobNotification, BatchJobRetry, BatchJobSizeFilter,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::time::Duration;

fn pair(key: &str, value: &str) -> BatchJobKV {
    BatchJobKV { key: key.into(), value: value.into(), ..Default::default() }
}

fn rule(kind: &str) -> BatchJobExpireFilter {
    BatchJobExpireFilter { type_: kind.into(), ..Default::default() }
}

fn version(name: &str, age_secs: i64) -> ObjectInfo {
    ObjectInfo { name: name.into(), mod_time: Timestamp::from_unix(Timestamp::now().timestamp() - age_secs, 0).unwrap(), size: 100, ..Default::default() }
}

fn marker(name: &str) -> ObjectInfo {
    ObjectInfo { delete_marker: true, ..version(name, 10) }
}

fn sized(json: serde_json::Value) -> BatchJobSizeFilter {
    serde_json::from_value(json).unwrap()
}

#[test]
fn a_rule_matches_regular_versions_or_delete_markers_by_its_type() {
    let now = Timestamp::now();
    assert!(rule("object").matches(&version("a", 10), now));
    assert!(!rule("object").matches(&marker("a"), now));
    assert!(rule("deleted").matches(&marker("a"), now));
    assert!(!rule("deleted").matches(&version("a", 10), now));
    assert!(!rule("unknown").matches(&version("a", 10), now), "a rule of no known type matches nothing");
}

#[test]
fn a_rule_matches_names_by_wildcard_and_ages_by_older_than() {
    let now = Timestamp::now();
    let named = BatchJobExpireFilter { name: "*.log".into(), ..rule("object") };
    assert!(named.matches(&version("app.log", 10), now));
    assert!(!named.matches(&version("app.txt", 10), now));

    let aged = BatchJobExpireFilter { older_than: s3lite_services::pkg::xtime::Duration(Duration::from_secs(3600)), ..rule("object") };
    assert!(!aged.matches(&version("a", 60), now), "younger than the age asked for");
    assert!(aged.matches(&version("a", 7200), now));

    let before = Timestamp::from_unix(now.timestamp() - 1000, 0).unwrap();
    let dated = BatchJobExpireFilter { created_before: Some(before), ..rule("object") };
    assert!(dated.matches(&version("a", 5000), now));
    assert!(!dated.matches(&version("a", 10), now));
}

#[test]
fn a_rule_matches_the_tags_and_the_metadata_a_version_has_in_full() {
    let now = Timestamp::now();
    let tagged = BatchJobExpireFilter { tags: vec![pair("team", "blue*"), pair("env", "prod")], ..rule("object") };
    let mut object = version("a", 10);
    object.user_tags = "team=blue-one&env=prod".into();
    assert!(tagged.matches(&object, now));
    object.user_tags = "team=blue-one".into();
    assert!(!tagged.matches(&object, now), "every tag of the rule has to be there");
    object.user_tags = String::new();
    assert!(!tagged.matches(&object, now));
    object.user_tags = "%%%".into();
    assert!(!tagged.matches(&object, now), "tags that do not parse match nothing");

    let with_meta = BatchJobExpireFilter { metadata: vec![pair("x-amz-meta-origin", "paris"), pair("content-type", "text/*")], ..rule("object") };
    let mut object = version("a", 10);
    object.user_defined.insert("x-amz-meta-origin".into(), "paris".into());
    object.user_defined.insert("content-type".into(), "text/plain".into());
    object.user_defined.insert("x-internal".into(), "ignored".into());
    assert!(with_meta.matches(&object, now));
    object.user_defined.remove("content-type");
    assert!(!with_meta.matches(&object, now));

    // delete markers carry neither tags nor metadata: those filters do not apply to them
    let on_markers = BatchJobExpireFilter { tags: vec![pair("team", "blue")], metadata: vec![pair("x-amz-meta-origin", "paris")], ..rule("deleted") };
    assert!(on_markers.matches(&marker("a"), now));
}

#[test]
fn a_rule_matches_the_sizes_inside_its_bounds() {
    let now = Timestamp::now();
    let bounded = BatchJobExpireFilter { size: sized(serde_json::json!({"lessThan": "1KiB", "greaterThan": 10})), ..rule("object") };
    assert!(bounded.matches(&version("a", 10), now));
    let mut big = version("a", 10);
    big.size = 5000;
    assert!(!bounded.matches(&big, now));
    let mut tiny = version("a", 10);
    tiny.size = 5;
    assert!(!bounded.matches(&tiny, now));
}

#[test]
fn tag_maps_are_parsed_from_encoded_tags() {
    assert_eq!(parse_tag_map("").unwrap().len(), 0);
    assert_eq!(parse_tag_map("a=1&b=2").unwrap().get("b").map(String::as_str), Some("2"));
    assert!(parse_tag_map("%%%").is_none());
}

#[test]
fn a_rule_is_valid_when_its_type_and_filters_make_sense() {
    assert!(rule("object").ensure_valid().is_ok());
    assert!(rule("deleted").ensure_valid().is_ok());
    assert!(rule("weird").ensure_valid().failure().to_string().contains("invalid batch-expire type"));
    assert!(BatchJobExpireFilter { tags: vec![pair("a", "b")], ..rule("deleted") }.ensure_valid().failure().to_string().contains("can't have tags or metadata"));
    assert!(BatchJobExpireFilter { metadata: vec![pair("a", "b")], ..rule("deleted") }.ensure_valid().is_err());
    assert!(BatchJobExpireFilter { tags: vec![pair("", "b")], ..rule("object") }.ensure_valid().failure().to_string().contains("key can't be empty"));
}

#[test]
fn a_rule_is_valid_when_its_purge_size_and_dates_make_sense() {
    assert!(BatchJobExpireFilter { purge: BatchJobExpirePurge { retain_versions: -1, ..Default::default() }, ..rule("object") }.ensure_valid().is_err());
    assert!(BatchJobExpirePurge { retain_versions: 3, ..Default::default() }.ensure_valid().is_ok());
    assert!(BatchJobExpireFilter { size: sized(serde_json::json!({"lessThan": 10, "greaterThan": 20})), ..rule("object") }.ensure_valid().is_err());
    let future = Timestamp::from_unix(Timestamp::now().timestamp() + 86400, 0).unwrap();
    assert!(BatchJobExpireFilter { created_before: Some(future), ..rule("object") }.ensure_valid().failure().to_string().contains("in the future"));
    let past = Timestamp::from_unix(1_000_000_000, 0).unwrap();
    assert!(BatchJobExpireFilter { created_before: Some(past), ..rule("object") }.ensure_valid().is_ok());
}

fn definition(bucket: &str, rules: Vec<BatchJobExpireFilter>) -> BatchJobExpire {
    BatchJobExpire { api_version: "v1".into(), bucket: bucket.into(), rules, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_definition_needs_a_known_version_an_existing_bucket_and_valid_rules() {
    let server = TestServer::start("expire-valid").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();
    let job = BatchJobRequest::default();
    definition("bucket", vec![rule("object")]).ensure_valid(&ctx, &job, &*api).await.unwrap();

    let wrong_version = BatchJobExpire { api_version: "v2".into(), ..definition("bucket", vec![]) };
    assert!(wrong_version.ensure_valid(&ctx, &job, &*api).await.failure().to_string().contains("Unsupported batch expire API version"));
    assert!(definition("", vec![]).ensure_valid(&ctx, &job, &*api).await.failure().to_string().contains("Bucket argument missing"));
    assert!(definition("missing", vec![]).ensure_valid(&ctx, &job, &*api).await.failure().to_string().contains("does not exist"));
    let invalid_name = definition("a", vec![]).ensure_valid(&ctx, &job, &*api).await.failure();
    assert!(!invalid_name.to_string().is_empty());

    let too_many = definition("bucket", (0..=MAX_BATCH_RULES).map(|_| rule("object")).collect());
    assert!(too_many.ensure_valid(&ctx, &job, &*api).await.failure().to_string().contains("more than 50 rules"));
    assert!(definition("bucket", vec![rule("weird")]).ensure_valid(&ctx, &job, &*api).await.failure().to_string().contains("Invalid batch expire rule"));
    let bad_retry = BatchJobExpire { retry: BatchJobRetry { attempts: -1, ..Default::default() }, ..definition("bucket", vec![]) };
    assert!(bad_retry.ensure_valid(&ctx, &job, &*api).await.failure().to_string().contains("Invalid batch expire retry configuration"));
    let error = BatchExpireJobError { description: "text".into() };
    assert_eq!((error.error(), error.to_string()), ("text".to_string(), "text".to_string()));
}

#[test]
fn what_the_job_does_to_a_version_is_what_its_submitter_has_to_be_allowed() {
    let plain = definition("bucket", vec![rule("object")]);
    let actions = |expire: &BatchJobExpire, version: &str| expire.expire_authz_requests("key", version, "a=b").into_iter().map(|asked| (asked.action, asked.version_id)).collect::<Vec<_>>();
    assert_eq!(
        actions(&plain, "v1"),
        vec![
            (policy::GET_OBJECT_ACTION, "v1".to_string()),
            (policy::GET_OBJECT_VERSION_ACTION, "v1".to_string()),
            (policy::DELETE_OBJECT_ACTION, "v1".to_string()),
            (policy::DELETE_OBJECT_VERSION_ACTION, "v1".to_string()),
        ]
    );
    assert!(!plain.tags_filtered());
    let by_tag = definition("bucket", vec![BatchJobExpireFilter { tags: vec![pair("a", "b")], ..rule("object") }]);
    assert!(by_tag.tags_filtered());
    let with_tags = actions(&by_tag, "");
    assert_eq!(with_tags.len(), 6);
    assert!(with_tags.iter().all(|(_, version)| version == "null"), "the null version is named");
    assert_eq!(with_tags[4].0, policy::GET_OBJECT_TAGGING_ACTION);
    assert_eq!(with_tags[5].0, policy::GET_OBJECT_VERSION_TAGGING_ACTION);
}

#[test]
fn the_failures_of_a_purge_count_the_versions_it_left_and_at_least_one() {
    let entry = |versions: i32, markers: i64| ExpireObjInfo { object_info: ObjectInfo { num_versions: versions, ..Default::default() }, expire_all: true, delete_marker_count: markers };
    let mut counts = BatchCounts::default();
    // four versions of which one is a marker, nothing removed
    counts.expire_all_failed(&entry(4, 1), PurgedCounts::default());
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (3, 1));
    // everything removed, yet the purge failed: one object counts
    let mut counts = BatchCounts::default();
    counts.expire_all_failed(&entry(1, 0), PurgedCounts { objects: 1, markers: 0 });
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (1, 0));
    // part of it removed
    let mut counts = BatchCounts::default();
    counts.expire_all_failed(&entry(5, 2), PurgedCounts { objects: 1, markers: 1 });
    assert_eq!((counts.objects_failed, counts.delete_markers_failed), (2, 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_outcome_of_a_job_is_sent_to_its_endpoint_with_its_token() {
    let server = TestServer::start("expire-notify").await;
    let ctx = Ctx::background();
    let quiet = definition("bucket", vec![]);
    quiet.notify(&server.app.repl, &ctx, b"{}".to_vec()).await.unwrap();

    let notifying = BatchJobExpire { notification_cfg: BatchJobNotification { endpoint: "http://notify.example/hook".into(), token: "Bearer abc".into(), ..Default::default() }, ..definition("bucket", vec![]) };
    // the configuration of the server installed an HTTP transport: take it away to see the refusal without one
    *server.app.repl.remote_instance_transport.write().unwrap() = None;
    let error = notifying.notify(&server.app.repl, &ctx, b"{}".to_vec()).await.failure();
    assert!(error.to_string().contains("transport is not initialized"), "{error}");

    let transport = RecordingTransport::answering(200);
    install_transport(&server, transport.clone());
    notifying.notify(&server.app.repl, &ctx, b"{\"done\":true}".to_vec()).await.unwrap();
    let seen = transport.seen.lock().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "http://notify.example/hook");
    assert!(seen[0].1.iter().any(|(name, value)| name == "authorization" && value == "Bearer abc"));
    assert_eq!(seen[0].2, b"{\"done\":true}");

    let without_token = BatchJobExpire { notification_cfg: BatchJobNotification { endpoint: "http://notify.example/hook".into(), ..Default::default() }, ..definition("bucket", vec![]) };
    without_token.notify(&server.app.repl, &ctx, Vec::new()).await.unwrap();
    assert!(!transport.seen.lock()[1].1.iter().any(|(name, _)| name == "authorization"));

    install_transport(&server, RecordingTransport::answering(500));
    let refused = notifying.notify(&server.app.repl, &ctx, Vec::new()).await.failure();
    assert!(refused.to_string().contains("500"), "{refused}");

    let cancelled = ctx.child();
    cancelled.cancel();
    assert!(notifying.notify(&server.app.repl, &cancelled, Vec::new()).await.is_err());
}
