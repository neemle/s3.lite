//! The read of an object from a replication target: the head that finds the version this node does not have,
//! the targets that may be read at all, and the body that follows the head.
use super::*;
use crate::*;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::with_replication_state;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, TARGET_PATH, VERSION, planned, remote, reply};
use crate::internal::bucket::replication;
use crate::prelude::*;
use crate::s3_client as s3c;
use http::{HeaderMap, Method, Response, StatusCode};
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use s3lite_ctx::Ctx;
use tokio::io::AsyncReadExt;

const SOURCE: &str = "source-bucket";

/// The registry of a test: one remote target, whose client answers from the planned wire.
fn target_registry(app: &'static AppState, target: TargetClient) -> Arc<BucketTargetSys> {
    let registry = with_replication_state(app);
    registry.arn_remotes_map.lock().insert(ARN.to_string(), ArnTarget { client: Some(Arc::new(target)), ..Default::default() });
    registry
}

fn head_reply(extra: &[(&str, &str)]) -> Response<ReqBody> {
    let mut headers = vec![
        ("last-modified", "Tue, 14 Nov 2023 22:13:20 GMT"),
        ("etag", "\"5d41402abc4b2a76b9719d911017c592\""),
        ("content-type", "text/csv"),
        ("content-length", "5"),
        ("x-amz-version-id", VERSION),
    ];
    headers.extend_from_slice(extra);
    reply(StatusCode::OK, &headers, "")
}

/// The answer of a replica that does not hold the version at all.
fn missing_head() -> Response<ReqBody> {
    reply(StatusCode::NOT_FOUND, &[("x-s3lite-error-code", "NoSuchVersion")], "")
}

fn registered_target() -> admin_types::BucketTarget {
    admin_types::BucketTarget { arn: ARN.into(), endpoint: "replica.example.test".into(), target_bucket: "replica-bucket".into(), credentials: admin_types::Credentials { access_key: "repl-access".into(), secret_key: "repl-secret".into(), ..Default::default() }, ..Default::default() }
}

fn request<'a>(ctx: &'a Ctx, options: &'a ObjectOptions, targets: &'a admin_types::BucketTargets) -> ProxyRequest<'a> {
    ProxyRequest { ctx, bucket: SOURCE, object: OBJECT, options, targets }
}

fn one_target() -> admin_types::BucketTargets {
    admin_types::BucketTargets { targets: vec![registered_target()], ..Default::default() }
}

#[tokio::test]
async fn the_head_of_a_replica_is_read_from_the_target_and_keeps_only_the_headers_that_describe_the_version() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![head_reply(&[
        ("x-amz-storage-class", "STANDARD_IA"),
        ("x-amz-replication-status", "COMPLETED"),
        ("x-amz-delete-marker", "false"),
        ("x-amz-meta-owner", "reports"),
        ("content-encoding", "gzip"),
        ("x-amz-tagging", "state=published"),
        ("x-amz-tagging-count", "1"),
        ("x-amz-object-tagging", "state=published"),
    ])]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());

    let (info, result) = proxy_head_to_replication_target(&app.repl, &request(&ctx, &options, &targets), None).await;
    assert!(result.proxy, "the target has the version");
    assert!(result.err.is_none());
    assert_eq!(info.bucket, SOURCE);
    assert_eq!(info.name, OBJECT);
    assert_eq!(info.version_id, VERSION);
    assert_eq!(info.size, 5);
    assert_eq!(info.e_tag, "5d41402abc4b2a76b9719d911017c592");
    assert_eq!(info.content_type, "text/csv");
    assert_eq!(info.content_encoding, "gzip", "the encoding of the replica is the one the reader must report");
    assert_eq!(info.storage_class, "STANDARD_IA");
    assert_eq!(info.replication_status, *replication::COMPLETED);
    assert_eq!(info.replication_status_internal, "COMPLETED");
    assert_eq!(info.user_tags, "state=published", "the tags of the replica come back as one string");
    assert_eq!(info.user_defined["X-Amz-Meta-Owner"], "reports", "the metadata keys come back in their canonical spelling");
    assert_eq!(info.mod_time, s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 0), "the date of the replica is the one its head reports");
    assert!(!info.user_defined.contains_key("x-amz-tagging-count"), "the tag count is not metadata of the version");
    assert!(!info.user_defined.contains_key("x-amz-object-tagging"), "the tags are not kept as metadata as well");

    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::HEAD);
    assert_eq!(requests[0].uri().path(), TARGET_PATH);
    assert_eq!(requests[0].headers()["x-amz-tagging-directive"], "ACCESS");
    assert_eq!(requests[0].headers()["x-s3lite-source-proxy-request"], "true");
}

#[tokio::test]
async fn a_target_that_may_not_be_proxied_is_skipped_and_the_error_of_the_one_that_was_reached_is_kept() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let registry = with_replication_state(app);
    let (down, wire) = planned(vec![Err(anyhow::anyhow!("dial tcp: replica.example.test:443: connection refused"))]);
    registry.arn_remotes_map.lock().insert(ARN.to_string(), ArnTarget { client: Some(Arc::new(down)), ..Default::default() });
    let (silent, _) = planned(vec![]);
    registry.arn_remotes_map.lock().insert("arn:disabled".to_string(), ArnTarget { client: Some(Arc::new(TargetClient { disable_proxy: true, arn: "arn:disabled".into(), ..silent })), ..Default::default() });

    let ctx = Ctx::background();
    let (options, targets) = (
        ObjectOptions::default(),
        admin_types::BucketTargets {
            targets: vec![
                registered_target(),
                admin_types::BucketTarget { arn: "arn:disabled".into(), endpoint: "silent.example.test".into(), target_bucket: "replica-bucket".into(), ..Default::default() },
                admin_types::BucketTarget { arn: "arn:unknown".into(), endpoint: "unknown.example.test".into(), target_bucket: "replica-bucket".into(), ..Default::default() },
            ],
            ..Default::default()
        },
    );

    let (info, result) = proxy_head_to_replication_target(&app.repl, &request(&ctx, &options, &targets), None).await;
    assert!(!result.proxy);
    assert!(info.name.is_empty());
    let error = result.err.expect("the target that was reached failed");
    assert!(error.to_string().contains("connection refused"), "{error}");
    wire.take_requests();
}

#[tokio::test]
async fn an_unsatisfiable_range_stops_the_search_at_the_target_that_reports_it() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![reply(StatusCode::RANGE_NOT_SATISFIABLE, &[("x-s3lite-error-code", "InvalidRange"), ("x-s3lite-error-desc", "range not satisfiable")], "")]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());
    let range = HTTPRangeSpec { is_suffix_length: false, start: 90, end: 99 };

    let (info, result) = proxy_head_to_replication_target(&app.repl, &request(&ctx, &options, &targets), Some(&range)).await;
    assert!(!result.proxy);
    assert!(info.name.is_empty());
    let error = result.err.expect("the range is the reason nothing was proxied");
    assert_eq!(s3c::to_error_response(&error).code, "InvalidRange");

    let requests = wire.take_requests();
    assert_eq!(requests[0].headers()["range"], "bytes=90-99");
}

#[tokio::test]
async fn a_request_that_was_itself_forwarded_by_another_site_is_not_proxied_again() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let registry = with_replication_state(app);
    let (target, wire) = planned(vec![]);
    registry.arn_remotes_map.lock().insert(ARN.to_string(), ArnTarget { client: Some(Arc::new(target)), ..Default::default() });
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions { proxy_header_set: true, ..Default::default() }, one_target());

    let (info, result) = proxy_head_to_replication_target(&app.repl, &request(&ctx, &options, &targets), None).await;
    assert!(!result.proxy && result.err.is_none());
    assert!(info.name.is_empty());
    assert!(wire.take_requests().is_empty(), "the target is not asked twice for the same read");
}

#[tokio::test]
async fn the_body_of_a_replica_is_read_from_the_target_that_has_its_head() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![head_reply(&[]), reply(StatusCode::OK, &[("content-length", "5"), ("etag", "\"5d41402abc4b2a76b9719d911017c592\""), ("content-type", "text/csv")], "repor")]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());

    let (reader, result, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request(&ctx, &options, &targets), None, HeaderMap::new()).await;
    assert!(result.proxy);
    assert!(error.is_none(), "{error:?}");
    let mut reader = reader.expect("the replica is read through");
    assert_eq!(reader.obj_info.name, OBJECT);
    let mut body = Vec::new();
    reader.reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"repor");
    reader.close().unwrap();

    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method(), Method::GET);
    assert_eq!(requests[1].headers()["if-match"], "\"5d41402abc4b2a76b9719d911017c592\"", "the body must be the version the head found");
}

#[tokio::test]
async fn a_ranged_read_of_a_replica_reports_the_size_of_the_whole_object_from_the_content_range() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![
        head_reply(&[("content-range", "bytes 1-3/5")]),
        reply(StatusCode::PARTIAL_CONTENT, &[("content-length", "3"), ("content-range", "bytes 1-3/5"), ("etag", "\"5d41402abc4b2a76b9719d911017c592\"")], "epo"),
    ]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());
    let range = HTTPRangeSpec { is_suffix_length: false, start: 1, end: 3 };

    let (reader, result, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request(&ctx, &options, &targets), Some(&range), HeaderMap::new()).await;
    assert!(result.proxy);
    assert!(error.is_none(), "{error:?}");
    let mut reader = reader.expect("the range is read through");
    assert_eq!(reader.obj_info.size, 5, "the size of the object, not of the range");
    let mut body = Vec::new();
    reader.reader.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"epo");

    let requests = wire.take_requests();
    assert_eq!(requests[1].headers()["range"], "bytes=1-3");
}

#[tokio::test]
async fn a_read_of_a_replica_that_the_target_refuses_is_reported_and_nothing_is_proxied() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, _) = remote(vec![head_reply(&[]), reply(StatusCode::FORBIDDEN, &[("x-s3lite-error-code", "AccessDenied")], "")]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());

    let (reader, result, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request(&ctx, &options, &targets), None, HeaderMap::new()).await;
    assert!(reader.is_none());
    assert!(result.proxy, "the head did find the version");
    assert_eq!(s3c::to_error_response(&error.expect("the body could not be read")).code, "AccessDenied");
}

#[tokio::test]
async fn the_proxy_targets_of_a_bucket_are_the_targets_its_rule_selects() {
    let app = Box::leak(Box::new(AppState::new()));
    let config = replication::Config {
        role_arn: ARN.into(),
        rules: vec![replication::Rule { id: "reports".into(), status: replication::ENABLED.into(), priority: 1, destination: replication::Destination { bucket: "replica-bucket".into(), arn: ARN.into(), ..Default::default() }, ..Default::default() }],
        ..Default::default()
    };
    with_bucket_configs(app, BucketConfigs::with_replication(SOURCE, config));
    with_replication_state(app).update_all_targets(SOURCE, Some(&one_target()));
    let ctx = Ctx::background();
    let targets = get_proxy_targets(app, &ctx, SOURCE, OBJECT, &ObjectOptions::default()).await;
    assert_eq!(targets.targets.len(), 1);
    assert_eq!(targets.targets[0].arn, ARN, "the rule selects the target of the bucket");
}

#[tokio::test]
async fn a_bucket_without_a_replication_config_has_no_proxy_targets() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let ctx = Ctx::background();
    assert!(get_proxy_targets(app, &ctx, "unconfigured", OBJECT, &ObjectOptions::default()).await.targets.is_empty());

    let unreadable = BucketConfigs { unreadable: vec!["broken".to_string()], ..Default::default() };
    with_bucket_configs(app, unreadable);
    assert!(get_proxy_targets(app, &ctx, "broken", OBJECT, &ObjectOptions::default()).await.targets.is_empty(), "an unreadable config is no config");
}
#[tokio::test]
async fn a_read_of_a_replica_that_holds_nothing_is_answered_by_this_node() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![missing_head()]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());

    let (reader, result, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request(&ctx, &options, &targets), None, HeaderMap::new()).await;
    assert!(reader.is_none());
    assert!(!result.proxy, "no replica holds the version, so this node answers the read itself");
    assert!(error.is_none(), "the absence of the version is not an error of the proxying");
    assert_eq!(wire.take_requests().len(), 1, "the replicas were probed once each");
}

#[tokio::test]
async fn a_range_that_cannot_be_phrased_as_a_header_skips_the_target_it_was_meant_for() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());
    let range = HTTPRangeSpec { is_suffix_length: false, start: 40, end: 10 };

    let (info, result) = proxy_head_to_replication_target(&app.repl, &request(&ctx, &options, &targets), Some(&range)).await;
    assert!(!result.proxy);
    assert!(result.err.is_none(), "a range this node cannot write down is not a fault of the replica");
    assert!(info.name.is_empty());
    assert!(wire.take_requests().is_empty(), "the replica is never asked with a range that has no end before its start");
}

#[tokio::test]
async fn an_endpoint_the_node_holds_offline_is_not_asked_for_a_proxied_read() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(Vec::new());
    let registry = target_registry(app, target);
    // The registry learns an endpoint from its first probe; only after that can a failure hold it offline.
    let endpoint = url::Url::parse("https://replica.example.test").expect("a fixed endpoint");
    registry.is_offline(&endpoint);
    tokio::task::yield_now().await;
    registry.mark_offline(&endpoint);

    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());
    let (info, result) = proxy_head_to_replication_target(&app.repl, &request(&ctx, &options, &targets), None).await;
    assert!(!result.proxy, "the only replica is known to be down");
    assert!(result.err.is_none(), "a target that was never asked leaves no error behind: {:?}", result.err);
    assert!(info.name.is_empty());
    assert!(wire.take_requests().is_empty(), "an offline endpoint is not asked for the version");
}


/// The caller's own precondition (If-Match, If-None-Match) is evaluated against the version the
/// replica holds: the head that found the version does not carry the precondition, so the read of
/// the body is the place where it is honoured.
#[tokio::test]
async fn a_caller_whose_precondition_the_version_of_the_replica_does_not_meet_is_never_given_its_body() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![head_reply(&[])]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let refused: CheckPreconditionFn = Arc::new(|_info: ObjectInfo| Box::pin(async { true }));
    let (options, targets) = (ObjectOptions { check_precond_fn: Some(refused), ..Default::default() }, one_target());

    let (reader, result, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request(&ctx, &options, &targets), None, HeaderMap::new()).await;
    assert!(result.proxy, "the replica does hold the version the caller asked for");
    assert!(reader.is_none(), "the caller may not have this version, so no reader is handed over");
    let error = error.expect("a precondition that does not hold is an answer, not a silent fallback to this node");
    assert!(s3lite_types::cmd::is_err_precondition_failed(&error), "the caller learns it is its own precondition that failed: {error}");

    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1, "the body of a version the caller may not read is never asked for");
    assert_eq!(requests[0].method(), Method::HEAD);
}

/// A target that answers a ranged read without telling the size of the whole object cannot be
/// proxied through: the reader would report the length of the range as the size of the version.
#[tokio::test]
async fn a_replica_that_answers_a_ranged_read_without_the_size_of_the_whole_object_is_not_read_through() {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let (target, wire) = remote(vec![
        head_reply(&[("content-range", "bytes 1-3/5")]),
        reply(StatusCode::PARTIAL_CONTENT, &[("content-length", "3"), ("etag", "\"5d41402abc4b2a76b9719d911017c592\"")], "epo"),
    ]);
    target_registry(app, target);
    let ctx = Ctx::background();
    let (options, targets) = (ObjectOptions::default(), one_target());
    let range = HTTPRangeSpec { is_suffix_length: false, start: 1, end: 3 };

    let (reader, result, error) = proxy_get_to_replication_target(app.host_ports(), &app.repl, &request(&ctx, &options, &targets), Some(&range), HeaderMap::new()).await;
    assert!(result.proxy, "the head of the replica did find the range");
    assert!(reader.is_none(), "an answer that does not say how large the object is cannot be turned into a reader");
    let error = error.expect("the unusable answer of the replica is reported instead of a wrong size");
    assert!(error.to_string().contains("Content-Range"), "the missing header is named: {error}");

    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2, "the body was asked for and its answer was rejected");
    assert_eq!(requests[1].headers()["range"], "bytes=1-3");
}
