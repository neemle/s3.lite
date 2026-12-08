use super::target_admin_tests::{ARN, RemoteBucket, SOURCE, registry, target};
use super::target_metadata_tests::BucketDocuments;
use super::BucketTargetSys;
use crate::internal::bucket::{object::lock, replication};
use crate::prelude::*;
use crate::*;
use http::{Method, Request, Response, StatusCode, header::HeaderValue};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, full_body};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const HOST_ID: &str = "7a5640e0f1c69adc";

struct RemoteDestination {
    bucket: StatusCode,
    object_lock: StatusCode,
    lock_enabled: bool,
    host_id: Option<HeaderValue>,
    readiness_failure: bool,
    readiness_calls: AtomicUsize,
}

impl Default for RemoteDestination {
    fn default() -> Self {
        Self {
            bucket: StatusCode::OK,
            object_lock: StatusCode::OK,
            lock_enabled: true,
            host_id: None,
            readiness_failure: false,
            readiness_calls: AtomicUsize::new(0),
        }
    }
}

#[async_trait::async_trait]
impl RoundTripper for RemoteDestination {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        let uri = request.uri();
        let mut response = Response::builder();
        let (status, body) = match (request.method(), uri.path(), uri.query()) {
            (&Method::HEAD, _, _) => (self.bucket, ""),
            (&Method::GET, "/s3lite/health/ready", _) => {
                self.readiness_calls.fetch_add(1, Relaxed);
                if self.readiness_failure {
                    return Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into());
                }
                if let Some(id) = &self.host_id {
                    response = response.header("x-amz-id-2", id);
                }
                (StatusCode::OK, "")
            }
            (&Method::GET, _, Some(query)) if query.contains("object-lock") => (self.object_lock, self.lock_config()),
            (method, path, query) => panic!("unexpected destination request {method} {path} {query:?}"),
        };
        Ok(response.status(status).body(full_body(Bytes::from_static(body.as_bytes())))?)
    }
}

impl RemoteDestination {
    fn lock_config(&self) -> &'static str {
        if self.lock_enabled {
            "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"
        } else {
            "<ObjectLockConfiguration/>"
        }
    }
}

struct SourceLock(bool);
s3lite_service_core::impl_hub_any!(SourceLock);

#[async_trait::async_trait]
impl BucketObjectLockQueries for SourceLock {
    async fn get_value(&self, _: &str) -> Result<lock::Retention> {
        Ok(lock::Retention { lock_enabled: self.0, ..Default::default() })
    }
}

fn destination(ctx: &Ctx, remote: Arc<RemoteDestination>, locked: bool) -> Arc<BucketTargetSys> {
    let registry = Arc::new(registry(ctx, RemoteBucket::versioned(), true));
    registry.repl.remote_target_transport.svc_set(Some(remote));
    registry.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(SourceLock(locked))));
    registry.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(BucketDocuments::default())));
    *registry.app.cells.rt.srv_port.write() = "9001".into();
    registry.app.cells.rt.node_names_hex.write().insert(HOST_ID.into(), ());
    registry.repl.bucket_target_sys.svc_set(Some(registry.clone()));
    let mut config = target();
    config.endpoint = "127.0.0.1:9000".into();
    registry.update_all_targets(SOURCE, Some(&admin_types::BucketTargets { targets: vec![config] }));
    registry
}

fn role(arn: &str) -> replication::Config {
    replication::Config { role_arn: arn.into(), ..Default::default() }
}

#[tokio::test]
async fn validates_legacy_roles_and_rule_destinations_and_rejects_invalid_arns() {
    let ctx = Ctx::background();
    let registry = destination(&ctx, Arc::new(RemoteDestination::default()), false);
    let validator: &dyn RemoteTargetValidation = registry.as_ref();
    let mut rules = replication::Config::default();
    rules.rules.push(replication::Rule {
        destination: replication::Destination { arn: ARN.into(), ..Default::default() },
        ..Default::default()
    });
    let (same, error) = validator.validate_replication_destination(&ctx, SOURCE, &rules, None).await;
    assert!(!same);
    assert_eq!(error.code, NO_ERROR.code);

    for (arn, expected) in [
        ("", ERR_REMOTE_TARGET_NOT_FOUND_ERROR),
        ("malformed", ERR_BUCKET_REMOTE_ARN_INVALID),
        ("arn:s3lite:other:us-east-1:remote-id:destination", ERR_BUCKET_REMOTE_ARN_TYPE_INVALID),
        ("arn:s3lite:replication:us-east-1:missing-id:destination", ERR_REMOTE_TARGET_NOT_FOUND_ERROR),
    ] {
        let (same, error) = validator.validate_replication_destination(&ctx, SOURCE, &role(arn), None).await;
        assert!(!same);
        assert_eq!(error.code, ERROR_CODES.to_api_err(expected).code);
    }
    ctx.cancel();
}

#[tokio::test]
async fn an_endpoint_on_the_local_server_port_is_reported_as_the_same_target() {
    let ctx = Ctx::background();
    let registry = destination(&ctx, Arc::new(RemoteDestination::default()), false);
    *registry.app.cells.rt.srv_port.write() = "9000".into();
    let admin_types::BucketTargets { mut targets } = registry.list_bucket_targets(&ctx, SOURCE).unwrap();
    let remote = admin_types::BucketTarget {
        endpoint: "127.0.0.1:9002".into(),
        arn: "arn:s3lite:replication:us-east-1:second-id:archive".into(),
        target_bucket: "archive".into(),
        ..targets[0].clone()
    };
    targets.push(remote);
    let rules = targets.iter().map(|target| replication::Rule {
        destination: replication::Destination { arn: target.arn.clone(), ..Default::default() },
        ..Default::default()
    }).collect();
    registry.update_all_targets(SOURCE, Some(&admin_types::BucketTargets { targets }));
    let config = replication::Config { rules, ..Default::default() };

    let (same, error) = validate_replication_destination_in(registry.app, &ctx, SOURCE, &config, None).await;

    assert!(same);
    assert_eq!(error.code, NO_ERROR.code);
    ctx.cancel();
}

#[tokio::test]
async fn readiness_without_a_local_identity_allows_replication() {
    let ctx = Ctx::background();
    for readiness_failure in [false, true] {
        let remote = Arc::new(RemoteDestination { readiness_failure, ..Default::default() });
        let registry = destination(&ctx, remote.clone(), false);
        let options = ValidateReplicationDestinationOptions { check_ready: true, ..Default::default() };
        let (same, error) =
            validate_replication_destination_in(registry.app, &ctx, SOURCE, &role(ARN), Some(&options)).await;
        assert!(!same);
        assert_eq!(error.code, NO_ERROR.code);
        assert_eq!(remote.readiness_calls.load(Relaxed), 1);
        assert_eq!(options.check_ready_err.iter().next().unwrap().value().is_some(), readiness_failure);
    }
    ctx.cancel();
}

#[tokio::test]
async fn invalid_readiness_endpoint_is_rejected_before_the_request_is_sent() {
    let ctx = Ctx::background();
    let remote = Arc::new(RemoteDestination::default());
    let registry = destination(&ctx, remote.clone(), false);
    let endpoint = s3lite_urlkit::URL { scheme: "http".into(), host: "bad host".into(), ..Default::default() };

    let error = check_remote_endpoint(registry.app, &ctx, &endpoint).await.unwrap_err();

    assert!(error.is::<http::Error>());
    assert_eq!(remote.readiness_calls.load(Relaxed), 0);
    ctx.cancel();
}

#[tokio::test]
async fn destination_validation_skips_object_lock_when_the_source_does_not_use_it() {
    let ctx = Ctx::background();
    let remote = Arc::new(RemoteDestination { object_lock: StatusCode::FORBIDDEN, ..Default::default() });
    let registry = destination(&ctx, remote, false);
    let options = ValidateReplicationDestinationOptions { check_remote_bucket: true, ..Default::default() };

    let (_, error) = validate_replication_destination_in(registry.app, &ctx, SOURCE, &role(ARN), Some(&options)).await;

    assert_eq!(error.code, NO_ERROR.code);
    ctx.cancel();
}

#[tokio::test]
async fn compares_the_readiness_identity_once_and_reuses_the_result() {
    let ctx = Ctx::background();
    let remote = Arc::new(RemoteDestination { host_id: Some(HeaderValue::from_static(HOST_ID)), ..Default::default() });
    let registry = destination(&ctx, remote.clone(), false);
    let options = ValidateReplicationDestinationOptions { check_ready: true, ..Default::default() };
    for _ in 0..2 {
        let (same, error) =
            validate_replication_destination_in(registry.app, &ctx, SOURCE, &role(ARN), Some(&options)).await;
        assert!(same);
        assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_BUCKET_REMOTE_IDENTICAL_TO_SOURCE).code);
    }
    assert_eq!(remote.readiness_calls.load(Relaxed), 1);
    ctx.cancel();
}

#[tokio::test]
async fn checks_the_bucket_and_requires_remote_object_lock_when_the_source_uses_it() {
    let ctx = Ctx::background();
    let options = ValidateReplicationDestinationOptions {
        check_remote_bucket: true, check_ready: true, ..Default::default()
    };
    let remote = Arc::new(RemoteDestination::default());
    let registry = destination(&ctx, remote.clone(), true);
    let (_, error) = validate_replication_destination_in(registry.app, &ctx, SOURCE, &role(ARN), Some(&options)).await;
    assert_eq!(error.code, NO_ERROR.code);
    assert_eq!(remote.readiness_calls.load(Relaxed), 0);

    let remote = Arc::new(RemoteDestination { lock_enabled: false, ..Default::default() });
    let unlocked = destination(&ctx, remote, true);
    let (_, error) = validate_replication_destination_in(unlocked.app, &ctx, SOURCE, &role(ARN), Some(&options)).await;
    assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_REPLICATION_DESTINATION_MISSING_LOCK).code);

    let remote = Arc::new(RemoteDestination { object_lock: StatusCode::FORBIDDEN, ..Default::default() });
    let denied = destination(&ctx, remote, true);
    let (_, error) = validate_replication_destination_in(denied.app, &ctx, SOURCE, &role(ARN), Some(&options)).await;
    assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_REPLICATION_DESTINATION_MISSING_LOCK).code);
    ctx.cancel();
}

#[tokio::test]
async fn a_missing_or_unreadable_remote_bucket_fails_destination_validation() {
    let ctx = Ctx::background();
    let options = ValidateReplicationDestinationOptions { check_remote_bucket: true, ..Default::default() };
    for bucket in [StatusCode::NOT_FOUND, StatusCode::FORBIDDEN] {
        let remote = Arc::new(RemoteDestination { bucket, ..Default::default() });
        let registry = destination(&ctx, remote, false);
        let (_, error) =
            validate_replication_destination_in(registry.app, &ctx, SOURCE, &role(ARN), Some(&options)).await;
        assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR).code);
    }
    ctx.cancel();
}
