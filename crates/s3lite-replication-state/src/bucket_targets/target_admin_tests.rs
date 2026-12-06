use super::health_client::HealthClient;
use super::health_client_tests::HealthReplies;
use super::tests::target_registry_without_probes;
use super::{BucketTargetSys, DEFAULT_HEALTH_CHECK_DURATION};
use crate::internal::bucket::{bandwidth, versioning};
use crate::prelude::*;
use crate::*;
use http::{Method, Request, Response, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, full_body};

pub(super) struct RemoteBucket {
    head: StatusCode,
    versioning: StatusCode,
    versioning_status: &'static str,
}

impl RemoteBucket {
    pub(super) fn versioned() -> Self {
        Self { head: StatusCode::OK, versioning: StatusCode::OK, versioning_status: "Enabled" }
    }
}

#[async_trait::async_trait]
impl RoundTripper for RemoteBucket {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        let (status, body) = match (request.method(), request.uri().query()) {
            (&Method::HEAD, _) => (self.head, String::new()),
            (&Method::GET, Some(query)) if query.contains("versioning") => (
                self.versioning,
                format!(
                    "<VersioningConfiguration><Status>{}</Status></VersioningConfiguration>", self.versioning_status
                ),
            ),
            (method, query) => panic!("unexpected request {method} {query:?}"),
        };
        Ok(Response::builder().status(status).body(full_body(body.into()))?)
    }
}

struct SourceVersioning(bool);
s3lite_service_core::impl_hub_any!(SourceVersioning);

#[async_trait::async_trait]
impl BucketVersioningQueries for SourceVersioning {
    async fn enabled(&self, _: &str) -> bool {
        self.0
    }

    async fn prefix_enabled(&self, _: &str, _: &str) -> bool {
        panic!("registration checks versioning for the bucket")
    }

    async fn suspended(&self, _: &str) -> bool {
        panic!("registration checks whether versioning is enabled")
    }

    async fn prefix_suspended(&self, _: &str, _: &str) -> bool {
        panic!("registration checks versioning for the bucket")
    }

    async fn get_value(&self, _: &str) -> Result<versioning::Versioning> {
        panic!("registration reads only the enabled flag")
    }
}

pub(super) const SOURCE: &str = "source";
pub(super) const REMOTE: &str = "destination";
pub(super) const ARN: &str = "arn:s3lite:replication:us-east-1:remote-id:destination";

pub(super) fn target() -> admin_types::BucketTarget {
    let mut target = admin_types::BucketTarget {
        endpoint: "online.example:9000".into(),
        source_bucket: SOURCE.into(),
        target_bucket: REMOTE.into(),
        arn: ARN.into(),
        region: "us-east-1".into(),
        type_: admin_types::REPLICATION_SERVICE,
        ..Default::default()
    };
    target.credentials.access_key = "fixture-access".into();
    target.credentials.secret_key = "fixture-secret-for-signing".into();
    target
}

pub(super) fn registry(ctx: &Ctx, remote: RemoteBucket, versioned: bool) -> BucketTargetSys {
    let mut registry = target_registry_without_probes();
    registry.repl.remote_target_transport.svc_set(Some(Arc::new(remote)));
    registry.repl.bucket_monitor.svc_set(Some(bandwidth::new_monitor(ctx.to_token(), 1)));
    registry.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(SourceVersioning(versioned))));
    registry.hc_client = HealthClient { http: Arc::new(HealthReplies) };
    registry
}

#[tokio::test]
async fn registering_a_versioned_target_exposes_it_through_the_catalog() {
    let ctx = Ctx::background();
    let registry = registry(&ctx, RemoteBucket::versioned(), true);
    let mut target = target();
    target.bandwidth_limit = 4_096;
    let admin: &dyn RemoteTargetAdministration = &registry;
    let catalog: &dyn RemoteTargetCatalog = &registry;
    admin.set_target(&ctx, SOURCE, &target, false).await.unwrap();
    let client = catalog.get_remote_target_client(SOURCE, ARN).unwrap();
    assert_eq!((client.bucket.as_str(), client.arn.as_str()), (REMOTE, ARN));
    assert_eq!(client.health_check_duration, DEFAULT_HEALTH_CHECK_DURATION);
    assert_eq!(catalog.list_bucket_targets(&ctx, SOURCE).unwrap().targets, [target.clone()]);
    assert_eq!(catalog.list_targets(&ctx, SOURCE, "replication").len(), 1);
    assert_eq!(catalog.get_remote_bucket_target_by_arn(&ctx, SOURCE, ARN), target);
    assert_eq!(catalog.get_remote_arn(SOURCE, Some(&target), "new-id"), (ARN.into(), true));
    assert_eq!(registry.repl.bucket_monitor.buckets_throttle.read().len(), 1);

    let conflict = admin.set_target(&ctx, SOURCE, &target, false).await.unwrap_err();
    assert_eq!(conflict.downcast_ref::<BucketRemoteAlreadyExists>().unwrap().bucket, REMOTE);

    target.bandwidth_limit = 0;
    target.health_check_duration = Duration::from_secs(25);
    admin.set_target(&ctx, SOURCE, &target, true).await.unwrap();
    assert_eq!(catalog.get_remote_target_client(SOURCE, ARN).unwrap().health_check_duration, Duration::from_secs(25));
    assert!(registry.repl.bucket_monitor.buckets_throttle.read().is_empty());
    admin.delete(SOURCE);
    assert!(catalog.list_targets(&ctx, SOURCE, "").is_empty());
    ctx.cancel();
}

#[tokio::test]
async fn an_unconfigured_endpoint_is_rejected_before_contacting_the_remote_bucket() {
    let ctx = Ctx::background();
    let registry = registry(&ctx, RemoteBucket::versioned(), true);
    let mut target = target();
    target.endpoint.clear();

    let error = registry.set_target(&ctx, SOURCE, &target, false).await.unwrap_err();

    assert_eq!(error.downcast_ref::<BucketRemoteTargetNotFound>().unwrap().bucket, REMOTE);
    assert!(registry.arn_remotes_map.lock().is_empty());
    ctx.cancel();
}

#[tokio::test]
async fn a_legacy_nonreplication_target_can_be_revalidated_without_source_versioning() {
    let ctx = Ctx::background();
    let registry = registry(&ctx, RemoteBucket::versioned(), false);
    let mut target = target();
    target.type_ = Default::default();
    registry.update_all_targets(SOURCE, Some(&admin_types::BucketTargets { targets: vec![target.clone()] }));
    target.bandwidth_limit = 4_096;

    registry.set_target(&ctx, SOURCE, &target, true).await.unwrap();

    let listed = registry.list_bucket_targets(&ctx, SOURCE).unwrap();
    assert_eq!(listed.targets, [target]);
    ctx.cancel();
}

#[tokio::test]
async fn changing_a_target_endpoint_or_destination_uses_a_new_arn() {
    let ctx = Ctx::background();
    let registry = registry(&ctx, RemoteBucket::versioned(), true);
    let original = target();
    registry.update_all_targets(SOURCE, Some(&admin_types::BucketTargets { targets: vec![original.clone()] }));

    let new_endpoint = admin_types::BucketTarget { endpoint: "other.example:9000".into(), ..original.clone() };
    let new_bucket = admin_types::BucketTarget { target_bucket: "another-destination".into(), ..original };
    for changed in [new_endpoint, new_bucket] {
        let (arn, known) = registry.get_remote_arn(SOURCE, Some(&changed), "different-deployment");
        assert!(!known);
        let parsed = admin_types::parse_arn(&arn).unwrap();
        assert_eq!(parsed.bucket, changed.target_bucket);
        assert_eq!(parsed.id, "different-deployment");
    }
    let catalog: &dyn SitePeerTargetArns = &registry;
    let peer = admin_types::PeerInfo { endpoint: "http://online.example:9000".into(), ..Default::default() };
    assert_eq!(catalog.get_remote_arn_for_peer(SOURCE, &peer), "");
    ctx.cancel();
}

#[tokio::test]
async fn registration_distinguishes_missing_buckets_from_access_failures() {
    let ctx = Ctx::background();
    let target = target();
    let absent = registry(&ctx, RemoteBucket { head: StatusCode::NOT_FOUND, ..RemoteBucket::versioned() }, true);
    let missing = absent.set_target(&ctx, SOURCE, &target, false).await.unwrap_err();
    assert_eq!(missing.downcast_ref::<BucketRemoteTargetNotFound>().unwrap().bucket, REMOTE);
    let denied = registry(&ctx, RemoteBucket { head: StatusCode::FORBIDDEN, ..RemoteBucket::versioned() }, true);
    let error = denied.set_target(&ctx, SOURCE, &target, false).await.unwrap_err();
    let connection = error.downcast_ref::<RemoteTargetConnectionErr>().unwrap();
    assert_eq!((connection.bucket.as_str(), connection.access_key.as_str()), (REMOTE, "fixture-access"));
    assert!(denied.targets_map.lock().is_empty());

    let reachable_bucket = registry(&ctx, RemoteBucket::versioned(), true);
    let offline = admin_types::BucketTarget { endpoint: "offline.example:9000".into(), ..target };
    let error = reachable_bucket.set_target(&ctx, SOURCE, &offline, false).await.unwrap_err();
    assert!(error.downcast_ref::<RemoteTargetConnectionErr>().is_some());
    assert!(reachable_bucket.arn_remotes_map.lock().is_empty());
    ctx.cancel();
}

#[tokio::test]
async fn registration_requires_versioning_on_both_ends_and_preserves_query_errors() {
    let ctx = Ctx::background();
    let target = target();
    let no_source = registry(&ctx, RemoteBucket::versioned(), false);
    let error = no_source.set_target(&ctx, SOURCE, &target, false).await.unwrap_err();
    assert_eq!(error.downcast_ref::<BucketReplicationSourceNotVersioned>().unwrap().bucket, SOURCE);
    let suspended = RemoteBucket { versioning_status: "Suspended", ..RemoteBucket::versioned() };
    let no_destination = registry(&ctx, suspended, true);
    let error = no_destination.set_target(&ctx, SOURCE, &target, false).await.unwrap_err();
    assert_eq!(error.downcast_ref::<BucketRemoteTargetNotVersioned>().unwrap().bucket, REMOTE);
    let denied = registry(&ctx, RemoteBucket { versioning: StatusCode::FORBIDDEN, ..RemoteBucket::versioned() }, true);
    let error = denied.set_target(&ctx, SOURCE, &target, false).await.unwrap_err();
    assert_eq!(error.downcast_ref::<RemoteTargetConnectionErr>().unwrap().bucket, REMOTE);
    assert!(denied.arn_remotes_map.lock().is_empty());
    ctx.cancel();
}

#[tokio::test]
async fn metadata_reload_replaces_stale_clients_and_skips_an_unusable_endpoint() {
    let ctx = Ctx::background();
    let registry = registry(&ctx, RemoteBucket::versioned(), true);
    let admin: &dyn RemoteTargetAdministration = &registry;
    let valid = target();
    let mut malformed = valid.clone();
    malformed.arn = "arn:s3lite:replication::invalid:destination".into();
    malformed.endpoint.clear();
    let configurations = admin_types::BucketTargets { targets: vec![valid.clone(), malformed.clone()] };
    let mut metadata = new_bucket_metadata(SOURCE);
    metadata.bucket_target_config = None;
    admin.set(SOURCE, &metadata);
    metadata.bucket_target_config = Some(Arc::new(admin_types::BucketTargets::default()));
    admin.set(SOURCE, &metadata);
    metadata.bucket_target_config = Some(Arc::new(configurations.clone()));
    admin.set(SOURCE, &metadata);
    assert!(registry.arn_remotes_map.lock().contains_key(ARN));
    assert!(!registry.arn_remotes_map.lock().contains_key(&malformed.arn));

    admin.update_all_targets(SOURCE, Some(&configurations));
    assert_eq!(registry.list_bucket_targets(&ctx, SOURCE).unwrap().targets, [valid, malformed]);
    assert_eq!(registry.arn_remotes_map.lock().len(), 1);
    admin.update_all_targets(SOURCE, Some(&admin_types::BucketTargets::default()));
    assert!(registry.list_bucket_targets(&ctx, SOURCE).is_err());
    assert!(registry.arn_remotes_map.lock().is_empty());
    ctx.cancel();
}
