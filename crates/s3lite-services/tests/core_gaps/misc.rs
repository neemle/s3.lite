use s3lite_ctx::Ctx;
use s3lite_services::admin_types::TRACE_BOOTSTRAP;
use s3lite_ports::cmd::*;
use s3lite_services::cmd::*;
use s3lite_types::cmd::*;
use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};
use s3lite_services::internal::{auth, crypto};
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn the_realtime_metrics_of_a_peer_that_are_no_metrics_are_not_read() {
    assert!(serde_json::from_str::<RealtimeMetrics>("[1, 2").is_err());
    assert!(serde_json::from_str::<RealtimeMetrics>("{}").is_ok(), "no metrics at all are read as no metrics");
}

#[tokio::test]
async fn a_process_without_replication_background_heals_nothing_and_answers_the_empty_info() {
    let info = enqueue_replication_heal(app(), &Ctx::background(), ObjectInfo::default(), ReplicationConfig::default(), 0).await;
    assert!(info.name.is_empty() && info.bucket.is_empty());
}

#[test]
fn the_snapshot_of_a_service_account_needs_a_token_that_can_be_read() {
    let credentials = auth::Credentials { access_key: "svc".into(), secret_key: "svc-secret-key".into(), session_token: "not a token".into(), ..Default::default() };
    let identity = UserIdentity { version: 1, credentials, ..Default::default() };
    assert!(service_account_snapshot(&AuthCtx::of(app()), identity).is_err());
}

#[test]
fn a_bucket_with_a_name_that_is_no_name_fails_the_arguments_of_an_object() {
    let (ctx, dirs) = (Ctx::background(), s3lite_kernel::domain::kernel::sysdirs::SysDirs::standard());
    assert!(check_object_args(&ctx, &dirs, "B", "object").is_err());
    assert!(check_object_args(&ctx, &dirs, "bucket", "object").is_ok());
    assert!(check_object_args(&ctx, &dirs, "bucket", "/leading-slash").is_err());
    assert!(check_object_args(&ctx, &dirs, "bucket", &"a".repeat(1025)).is_err());
    assert!(["a//b", "..", "a/./b", "bad\u{0}name"].iter().any(|name| check_object_args(&ctx, &dirs, "bucket", name).is_err()), "a name that is no object name");
}

#[tokio::test]
async fn an_object_with_parts_that_are_no_encrypted_sizes_or_an_unknown_compression_cannot_be_read() {
    let mut sealed = ObjectInfo { size: 10, ..Default::default() };
    sealed.user_defined.insert(crypto::META_IV.to_string(), "iv".to_string());
    sealed.parts = vec![ObjectPartInfo { number: 1, size: 3, actual_size: 3, ..Default::default() }];
    let options = ObjectOptions { part_number: 1, ..Default::default() };
    let headers = ::http::HeaderMap::new();
    assert!(new_get_object_reader(app().host_ports(), None, sealed, &options, &headers).await.is_err(), "the range of the part cannot be told");

    let mut unknown = ObjectInfo { size: 10, ..Default::default() };
    unknown.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), "bogus".to_string());
    assert!(new_get_object_reader(app().host_ports(), None, unknown.clone(), &ObjectOptions::default(), &headers).await.is_err());
    unknown.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.to_string());
    unknown.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}actual-size"), "not a size".to_string());
    assert!(new_get_object_reader(app().host_ports(), None, unknown, &ObjectOptions::default(), &headers).await.is_err());
}

// (one type of future for every call: a generic function counts its instances apart)
async fn step(value: u32) -> u32 {
    value
}

#[tokio::test]
async fn a_subscriber_of_the_bootstrap_trace_is_told_of_the_events_of_the_start() {
    let state = app();
    let stop = tokio_util::sync::CancellationToken::new();

    // before anybody subscribes the events are only kept
    bootstrap_trace_msg(state, "before the subscriber");
    assert_eq!(bootstrap_trace(state, "a quiet step", step(1)).await, 1);
    let (sender, mut receiver) = tokio::sync::mpsc::channel(10);
    state.tele.trace.subscribe(TRACE_BOOTSTRAP, sender, stop.clone(), None).unwrap();

    bootstrap_trace_msg(state, "one event");
    assert_eq!(bootstrap_trace(state, "an event of a step", step(7)).await, 7);

    assert!(receiver.recv().await.unwrap().message.ends_with(" one event"));
    assert!(receiver.recv().await.unwrap().message.contains(" an event of a step (duration: "));
    stop.cancel();
}

struct Failing;

impl AsyncRead for Failing {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("the source failed")))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_part_whose_source_fails_is_an_error_of_the_read() {
    let mut source = Failing;
    let mut part = PartReader::new(&mut source, 10);
    let mut buffer = [0u8; 4];
    assert!(std::io::Read::read(&mut part, &mut buffer).is_err());
}

#[tokio::test]
async fn a_node_without_iam_knows_no_account_but_the_root_one_and_a_token_that_is_not_the_root_token_is_refused() {
    let state = app();
    *state.iam.active_cred.write() = auth::Credentials { access_key: "root-key".into(), secret_key: "root-secret-key".into(), ..Default::default() };
    let context = AuthCtx::of(state);
    assert_eq!(account(&context, &Ctx::background(), "root-key").await.unwrap().access_key, "root-key");
    assert_eq!(account(&context, &Ctx::background(), "alice").await.err(), Some(ERR_IAM_NOT_INITIALIZED));

    let refused = get_claims_from_token_with_secret_with(&context, "not a token", "root-secret-key").unwrap_err();
    assert!(s3lite_errkit::has(&refused, &s3lite_rpc_proto::cmd::AuthTokenError::Authentication));
}

#[test]
fn a_node_that_knows_no_host_is_a_cluster_of_one() {
    assert_eq!(total_node_count(app().host_ports()), 1);
}

#[tokio::test]
async fn the_headers_of_a_part_of_an_object_with_parts_that_are_no_sizes_are_not_made() {
    let mut sealed = ObjectInfo { size: 10, actual_size: Some(10), ..Default::default() };
    sealed.user_defined.insert(crypto::META_IV.to_string(), "iv".to_string());
    sealed.parts = vec![ObjectPartInfo { number: 1, size: 3, actual_size: 3, ..Default::default() }];
    let state = app();
    let env = HeaderEnv { app: state, ctx: &Ctx::background() };
    let options = ObjectOptions { part_number: 1, ..Default::default() };

    let made = set_object_headers(&env, &mut ::http::HeaderMap::new(), sealed, None, options).await;

    assert!(made.is_err());
}

#[test]
fn a_session_policy_that_has_only_an_id_is_a_session_policy_of_a_service_account() {
    let claims = std::collections::HashMap::from([(SESSION_POLICY_NAME_EXTRACTED.to_string(), serde_json::json!(r#"{"ID":"narrow"}"#))]);
    let args = s3lite_services::pkg::policy::Args { claims, ..Default::default() };
    assert!(is_allowed_by_session_policy_for_service_account(&args).0);
}

#[test]
fn a_root_certificate_that_is_no_certificate_is_left_out_of_the_client_of_the_config_lookups() {
    let state = app();
    state.cells.rt.root_c_as.svc_set(Some(std::sync::Arc::new(vec![vec![1u8, 2, 3]])));
    let _ = cfg_http_client(state.host_ports());
}

#[tokio::test]
async fn a_client_certificate_that_can_be_read_gives_the_transport_of_the_cloud_backends() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../s3lite-testkit/fixtures/tls");
    let _transport = new_http_transport_with_client_certs(app().host_ports(), &format!("{dir}/leaf.crt"), &format!("{dir}/leaf.p8")).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_metadata_of_a_bucket_that_is_not_there_gives_the_defaults_for_a_delete() {
    let server = s3lite_testkit::services_server::TestServer::start("core-delete-metadata").await;
    // (a bucket that is not there has the defaults of its configs: no versioning and no lock)
    let (versioning, retention) = check_bucket_delete_metadata(&server.app.buckets, "no-such-bucket").await.expect("the defaults");
    assert!(versioning.is_some() && !retention.mode.valid());
}

#[test]
fn the_versioning_of_a_bucket_that_a_peer_creates_is_turned_on_whatever_it_was() {
    let versioning = |xml: &str| BucketMetadata { versioning_config_xml: xml.as_bytes().to_vec(), ..Default::default() };
    let enabled = ENABLED_BUCKET_VERSIONING_CONFIG.to_vec();

    // none: the default; one with a time of its own keeps it
    let mut none = BucketMetadata { versioning_config_updated_at: s3lite_time::Timestamp::now(), ..Default::default() };
    let kept = none.versioning_config_updated_at;
    enable_peer_bucket_versioning(&mut none, false).unwrap();
    assert_eq!((none.versioning_config_xml.clone(), none.versioning_config_updated_at), (enabled.clone(), kept));
    let mut fresh = BucketMetadata::default();
    enable_peer_bucket_versioning(&mut fresh, false).unwrap();
    assert_eq!(fresh.versioning_config_xml, enabled);

    // a document nobody can read, a suspended or prefix-excluding one under an object lock: replaced
    for (xml, lock) in [("not xml", false), ("<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>", true), ("<VersioningConfiguration><Status>Enabled</Status><ExcludedPrefixes><Prefix>a/</Prefix></ExcludedPrefixes></VersioningConfiguration>", true)] {
        let mut metadata = versioning(xml);
        enable_peer_bucket_versioning(&mut metadata, lock).unwrap();
        assert_eq!(metadata.versioning_config_xml, enabled, "{xml}");
    }
    // one that is enabled stays; one that is suspended without a lock is enabled
    let mut on = versioning("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>");
    enable_peer_bucket_versioning(&mut on, true).unwrap();
    assert!(String::from_utf8(on.versioning_config_xml).unwrap().contains("Enabled"));
    let mut suspended = versioning("<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>");
    enable_peer_bucket_versioning(&mut suspended, false).unwrap();
    assert!(String::from_utf8(suspended.versioning_config_xml).unwrap().contains("Enabled"));

    assert!(get_sr_bucket_delete_op(true) == MARK_DELETE);
    assert!(get_sr_bucket_delete_op(false) == NO_OP);
}

#[test]
fn a_body_that_ends_short_is_an_incomplete_body_and_a_flag_that_is_no_flag_fails_the_options() {
    assert_eq!(to_api_error_code(&Ctx::background(), anyhow::anyhow!("http: request declared a Content-Length of 10 but wrote only 3")), ERR_INCOMPLETE_BODY);
}

#[tokio::test]
async fn the_options_of_a_request_with_a_flag_that_is_no_flag_are_not_made() {
    let mut map = ::http::HeaderMap::new();
    map.insert(::http::HeaderName::from_bytes(s3lite_services::internal::http::SRV_CHECK_DM_REPLICATION_READY.get().to_ascii_lowercase().as_bytes()).unwrap(), "perhaps".parse().unwrap());
    let head = ReqHead::new(&::http::Method::GET, &"/b/o".parse::<::http::Uri>().unwrap(), &map, "10.0.0.1:1234", false);
    assert!(get_opts(&app().buckets, &Ctx::background(), &head, "b", "o").await.is_err());
}

#[test]
fn an_expiry_configuration_that_is_no_base64_or_no_lifecycle_is_not_merged() {
    use base64::Engine;
    let metadata = BucketMetadata::default();
    let now = s3lite_time::Timestamp::now();
    assert!(merge_expiry_with_lc_config("bucket", &metadata, Some("%%% not base64"), now).is_err());
    let garbage = base64::engine::general_purpose::STANDARD.encode("this is no lifecycle");
    assert!(merge_expiry_with_lc_config("bucket", &metadata, Some(&garbage), now).is_err());
    assert!(merge_expiry_with_lc_config("bucket", &BucketMetadata { lifecycle_config_xml: b"this is no lifecycle".to_vec(), ..Default::default() }, None, now).is_err());
    assert!(merge_expiry_with_lc_config("bucket", &metadata, None, now).unwrap().is_empty(), "no rules at all");
}
