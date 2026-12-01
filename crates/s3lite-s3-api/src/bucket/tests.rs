use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use http::Method;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::engine_vocab::NO_OP;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_services::admin_types::ReplicationMRF;
use s3lite_services::cmd::{HubAny, NoPeers, ReplicationBacklog, ReplicationResync, ReplicationWorkers, ResyncOpts};
use s3lite_services::internal::bucket::versioning::Versioning;
use s3lite_types::cmd::BucketInfo;
use s3s::dto::CreateBucketConfiguration;
use s3s::{S3, S3ErrorCode};
use std::sync::Arc;

#[derive(Default)]
struct ResyncCleanup(parking_lot::Mutex<Vec<String>>);

impl HubAny for ResyncCleanup {
    fn hub_as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

#[async_trait::async_trait]
impl ReplicationResync for ResyncCleanup {
    async fn delete_resync_metadata(&self, _: &Ctx, bucket: &str) {
        self.0.lock().push(bucket.into());
    }

    async fn start_resync(&self, _: &Ctx, _: Arc<dyn ObjectLayer>, _: ResyncOpts) -> anyhow::Result<()> {
        unreachable!()
    }
    async fn cancel_resync_id(&self, _: &str) {
        unreachable!()
    }
    fn init_resync(&self, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> anyhow::Result<()> {
        unreachable!()
    }
}

#[async_trait::async_trait]
impl ReplicationBacklog for ResyncCleanup {
    async fn get_mrf(&self, _: &Ctx, _: &str) -> tokio::sync::mpsc::Receiver<ReplicationMRF> {
        unreachable!()
    }
}

impl ReplicationWorkers for ResyncCleanup {
    fn resize_worker_priority(&self, _: &str, _: usize, _: usize) {
        unreachable!()
    }
    fn active_workers(&self) -> usize {
        unreachable!()
    }
}

fn request<T>(
    api: &str,
    method: Method,
    input: T,
    region: &str,
    script: ScriptedObjects,
    policy: ScriptPolicy,
    metadata: ScriptMetadata,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let (request, objects, _, notifier) = request_with_notifier(
        api,
        ("bucket", ""),
        method,
        "/bucket",
        headers(&[]),
        input,
        script,
        policy,
        metadata,
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    state.cells.cfg.site.write().region = region.into();
    state.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    (request, objects, notifier)
}

fn create(
    lock_enabled: bool,
    constraint: Option<&str>,
    policy: ScriptPolicy,
    script: ScriptedObjects,
) -> (S3Request<CreateBucketInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let input = CreateBucketInput {
        bucket: "bucket".into(),
        object_lock_enabled_for_bucket: lock_enabled.then_some(true),
        create_bucket_configuration: constraint.map(|region| CreateBucketConfiguration {
            location_constraint: Some(BucketLocationConstraint::from(region.to_owned())),
            ..Default::default()
        }),
        ..Default::default()
    };
    request(
        "CreateBucket",
        Method::PUT,
        input,
        "eu-west-1",
        script,
        policy,
        ScriptMetadata::default(),
    )
}

#[tokio::test]
async fn bucket_location_and_head_express_the_default_region_in_their_own_formats() {
    for region in ["", "eu-west-1"] {
        let script = || ScriptedObjects {
            bucket: Some(BucketInfo { name: "bucket".into(), ..Default::default() }),
            ..Default::default()
        };
        let input = HeadBucketInput { bucket: "bucket".into(), ..Default::default() };
        let (head, objects, _) = request(
            "HeadBucket", Method::HEAD, input, region, script(), ScriptPolicy::default(), ScriptMetadata::default(),
        );
        let output = Adapter.head_bucket(head).await.unwrap().output;
        let announced = if region.is_empty() { "us-east-1" } else { region };
        assert_eq!(output.bucket_region.as_deref(), Some(announced));
        assert_eq!(objects.asked(), ["get_bucket_info bucket"]);

        let input = GetBucketLocationInput { bucket: "bucket".into(), ..Default::default() };
        let (location, objects, _) = request(
            "GetBucketLocation", Method::GET, input, region, script(), ScriptPolicy::default(), ScriptMetadata::default(),
        );
        let output = Adapter.get_bucket_location(location).await.unwrap().output;
        assert_eq!(output.location_constraint.as_ref().map(BucketLocationConstraint::as_str),
            (!region.is_empty()).then_some(region));
        assert_eq!(objects.asked(), ["get_bucket_info bucket"]);
    }
}

#[tokio::test]
async fn creating_a_locked_bucket_checks_both_permissions_and_announces_the_bucket() {
    let access = ScriptPolicy::default();
    let calls = access.calls.clone();
    let (request, objects, notifier) = create(true, Some("eu-west-1"), access, ScriptedObjects::default());

    let response = Adapter.create_bucket(request).await.unwrap();

    assert_eq!(response.output.location.as_deref(), Some("/bucket"));
    assert_eq!(
        *calls.lock(),
        [
            format!(
                "is_allowed {} bucket",
                policy::PUT_BUCKET_OBJECT_LOCK_CONFIGURATION_ACTION
            ),
            format!("is_allowed {} bucket", policy::PUT_BUCKET_VERSIONING_ACTION),
        ]
    );
    let made = objects.made_buckets.lock();
    let [(name, opts)] = made.as_slice() else {
        panic!("expected one bucket creation")
    };
    assert_eq!(name, "bucket");
    assert!(opts.lock_enabled);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::BUCKET_CREATED)]
    );
}

#[tokio::test]
async fn creating_a_locked_bucket_without_versioning_permission_stops_before_storage() {
    let access = ScriptPolicy {
        only: Some(vec![policy::PUT_BUCKET_OBJECT_LOCK_CONFIGURATION_ACTION]),
        ..Default::default()
    };
    let (request, objects, notifier) = create(true, None, access, ScriptedObjects::default());

    assert_eq!(
        Adapter.create_bucket(request).await.unwrap_err().code(),
        &S3ErrorCode::AccessDenied
    );
    assert!(objects.made_buckets.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn creating_in_a_different_region_stops_before_storage() {
    let (request, objects, _) = create(
        false,
        Some("ap-south-1"),
        ScriptPolicy::default(),
        ScriptedObjects::default(),
    );

    assert_eq!(
        Adapter.create_bucket(request).await.unwrap_err().code(),
        crate::errors::from_code(ERR_INVALID_REGION).code()
    );
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn creating_an_existing_bucket_returns_the_conflict_and_emits_no_event() {
    let objects = ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    let (request, objects, notifier) = create(false, None, ScriptPolicy::default(), objects);

    assert_eq!(
        Adapter.create_bucket(request).await.unwrap_err().code(),
        &S3ErrorCode::BucketAlreadyOwnedByYou
    );
    assert_eq!(objects.asked(), ["make_bucket bucket"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_bucket_creation_without_write_quorum_is_retryable_and_emits_no_event() {
    use s3lite_types::cmd::InsufficientWriteQuorum;
    use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_WRITE;

    let script = ScriptedObjects {
        make_bucket_error: parking_lot::Mutex::new(Some(InsufficientWriteQuorum::default().into())),
        ..Default::default()
    };
    let (request, layer, notifier) = create(false, None, ScriptPolicy::default(), script);

    let error = Adapter.create_bucket(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_SLOW_DOWN_WRITE).code());
    assert_eq!(error.status_code(), Some(http::StatusCode::SERVICE_UNAVAILABLE));
    assert_eq!(layer.asked(), ["make_bucket bucket"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_bucket_removed_during_delete_does_not_get_the_version_cleanup_hint() {
    use s3lite_types::cmd::BucketNotFound;

    let (request, _, _) = request(
        "DeleteBucket", Method::DELETE, (), "",
        ScriptedObjects::default(), ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let context = Cx::of(&request);
    let missing = BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into();

    let error = not_empty_hint(&context, "bucket", &missing).await;

    assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
    assert!(!error.message().unwrap().contains("delete all versions"));
}

#[tokio::test]
async fn head_and_location_show_the_bucket_region_in_their_respective_forms() {
    let objects = || ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    for (configured, head_value, location_value) in
        [("", "us-east-1", None), ("eu-west-1", "eu-west-1", Some("eu-west-1"))]
    {
        let head = HeadBucketInput {
            bucket: "bucket".into(),
            ..Default::default()
        };
        let (head, layer, _) = request(
            "HeadBucket",
            Method::HEAD,
            head,
            configured,
            objects(),
            ScriptPolicy::default(),
            ScriptMetadata::default(),
        );
        assert_eq!(
            head_bucket(head).await.unwrap().output.bucket_region.as_deref(),
            Some(head_value)
        );
        assert_eq!(layer.asked(), ["get_bucket_info bucket"]);

        let location = GetBucketLocationInput {
            bucket: "bucket".into(),
            ..Default::default()
        };
        let (location, layer, _) = request(
            "GetBucketLocation",
            Method::GET,
            location,
            configured,
            objects(),
            ScriptPolicy::default(),
            ScriptMetadata::default(),
        );
        assert_eq!(
            get_bucket_location(location)
                .await
                .unwrap()
                .output
                .location_constraint
                .as_ref()
                .map(BucketLocationConstraint::as_str),
            location_value,
        );
        assert_eq!(layer.asked(), ["get_bucket_info bucket"]);
    }
}

#[tokio::test]
async fn deleting_an_empty_bucket_uses_a_local_delete_and_announces_removal() {
    let input = DeleteBucketInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let script = ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    let (request, objects, notifier) = request(
        "DeleteBucket",
        Method::DELETE,
        input,
        "",
        script,
        ScriptPolicy::default(),
        ScriptMetadata::default(),
    );
    let resync = Arc::new(ResyncCleanup::default());
    Prepared::of(&request.extensions)
        .state
        .repl
        .replication_pool
        .set(Some(resync.clone()));

    Adapter.delete_bucket(request).await.unwrap();

    assert_eq!(objects.asked(), ["get_bucket_info bucket", "delete_bucket bucket"]);
    let options = &objects.deleted_buckets.lock()[0].1;
    assert_eq!(options.sr_delete_op, NO_OP);
    assert!(!options.force);
    assert_eq!(*resync.0.lock(), ["bucket"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::BUCKET_REMOVED)]
    );
}

#[tokio::test]
async fn deleting_a_nonempty_bucket_explains_version_cleanup_when_versioning_was_used() {
    for status in ["", "Enabled", "Suspended"] {
        let input = DeleteBucketInput {
            bucket: "bucket".into(),
            ..Default::default()
        };
        let script = ScriptedObjects {
            bucket: Some(BucketInfo::default()),
            bucket_not_empty: true,
            ..Default::default()
        };
        let metadata = ScriptMetadata {
            versioning: Some(Versioning {
                status: status.into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (request, _, notifier) = request(
            "DeleteBucket",
            Method::DELETE,
            input,
            "",
            script,
            ScriptPolicy::default(),
            metadata,
        );

        let error = Adapter.delete_bucket(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::BucketNotEmpty);
        assert_eq!(
            error.message().unwrap().contains("delete all versions"),
            !status.is_empty()
        );
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn lookup_and_delete_of_a_missing_bucket_only_query_bucket_storage() {
    use s3lite_types::cmd::BucketNotFound;

    let missing = || ScriptedObjects {
        bucket_info_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into())),
        ..Default::default()
    };
    let (head, head_objects, head_events) = request(
        "HeadBucket", Method::HEAD, HeadBucketInput { bucket: "bucket".into(), ..Default::default() },
        "", missing(), ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let (location, location_objects, location_events) = request(
        "GetBucketLocation", Method::GET, GetBucketLocationInput { bucket: "bucket".into(), ..Default::default() },
        "", missing(), ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let (delete, delete_objects, delete_events) = request(
        "DeleteBucket", Method::DELETE, DeleteBucketInput { bucket: "bucket".into(), ..Default::default() },
        "", missing(), ScriptPolicy::default(), ScriptMetadata::default(),
    );

    let observations = [
        (Adapter.head_bucket(head).await.unwrap_err(), head_objects, head_events),
        (Adapter.get_bucket_location(location).await.unwrap_err(), location_objects, location_events),
        (Adapter.delete_bucket(delete).await.unwrap_err(), delete_objects, delete_events),
    ];
    for (error, objects, notifier) in observations {
        assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
        assert_eq!(objects.asked(), ["get_bucket_info bucket"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_bucket_can_be_deleted_when_background_replication_is_disabled() {
    let (request, objects, notifier) = request(
        "DeleteBucket", Method::DELETE, DeleteBucketInput { bucket: "bucket".into(), ..Default::default() },
        "", ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() },
        ScriptPolicy::default(), ScriptMetadata::default(),
    );
    Prepared::of(&request.extensions).state.repl.replication_pool.set(None);

    Adapter.delete_bucket(request).await.unwrap();

    assert_eq!(objects.asked(), ["get_bucket_info bucket", "delete_bucket bucket"]);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::BUCKET_REMOVED)]);
}
