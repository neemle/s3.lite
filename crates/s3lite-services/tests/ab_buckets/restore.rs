//! Restore requests of transitioned objects: the validation of the request, the version it names, and when the restored
//! copy of a version has run out.
use crate::common::{BUCKET, Failure, ctx, metadata_sys, server_with_bucket, versioning_document};
use s3lite_config::internal::config;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ilm::{RestoreObjectRequestValidate, restored_copy_expires};
use s3lite_ilm::bucket_lifecycle::post_restore_opts;
use s3lite_notify::internal::event::target;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{BUCKET_VERSIONING_CONFIG, BucketConfigUpdates, buckets, document};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::{PoolDecommissionControl, ReplicationStatsUpdates};
use s3lite_types::cmd::{HTTPRangeSpecMethods, NotImplemented, ObjectInfo, TransitionedObject};
use s3lite_types::reloc::ilm::{RestoreObjectRequest, completed_restore_obj, parse_restore_request};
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
use s3lite_services::internal::bucket::lifecycle;
use s3lite_services::internal::bucket::object::lock;
use s3lite_time::Timestamp;

const VERSION: &str = "7b2fd3d0-8a5c-4a3d-a1de-6f7a2d4c9e11";

fn plain_request(days: i32) -> RestoreObjectRequest {
    parse_restore_request(format!("<RestoreRequest><Days>{days}</Days></RestoreRequest>").as_bytes()).unwrap()
}

fn select_request(bucket: &str, prefix: &str, encryption: &str) -> RestoreObjectRequest {
    let prefix = if prefix.is_empty() { String::new() } else { format!("<Prefix>{prefix}</Prefix>") };
    let document = format!(
        "<RestoreRequest><Type>SELECT</Type><Tier>Standard</Tier><SelectParameters><InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization><ExpressionType>SQL</ExpressionType><Expression>SELECT * FROM S3Object</Expression><OutputSerialization><CSV></CSV></OutputSerialization></SelectParameters><OutputLocation><S3><BucketName>{bucket}</BucketName>{prefix}<Encryption><EncryptionType>{encryption}</EncryptionType></Encryption></S3></OutputLocation></RestoreRequest>"
    );
    parse_restore_request(document.as_bytes()).unwrap()
}

async fn invalid(request: &RestoreObjectRequest, objects: &std::sync::Arc<dyn ObjectLayer>, message: &str) {
    let error = request.validate(&Ctx::background(), objects.clone()).await.failure();
    assert!(error.to_string().contains(message), "{message}: {error:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restore_request_must_fit_its_type() {
    let server = server_with_bucket("rst-validate").await;
    let objects = server.objects();
    let ctx = Ctx::background();

    plain_request(3).validate(&ctx, objects.clone()).await.unwrap();
    select_request(BUCKET, "out/", "AES256").validate(&ctx, objects.clone()).await.unwrap();

    let select = select_request(BUCKET, "out/", "AES256");
    let with_select_parameters = RestoreObjectRequest { select_parameters: select.select_parameters.clone(), ..plain_request(3) };
    invalid(&with_select_parameters, &objects, "Select parameters can only be specified with SELECT").await;
    invalid(&RestoreObjectRequest { select_parameters: None, ..select.clone() }, &objects, "requires select parameters").await;
    invalid(&RestoreObjectRequest { output_location: select.output_location.clone(), ..plain_request(3) }, &objects, "OutputLocation required only for SELECT").await;
    invalid(&RestoreObjectRequest { output_location: Default::default(), ..select.clone() }, &objects, "OutputLocation required for SELECT").await;
    invalid(&RestoreObjectRequest { days: 1, ..select.clone() }, &objects, "Days cannot be specified with SELECT").await;
    invalid(&plain_request(0), &objects, "at least 1").await;
    invalid(&select_request("nosuchbucket", "out/", "AES256"), &objects, "").await;
    invalid(&select_request(BUCKET, "", "AES256"), &objects, "Prefix is a required parameter").await;
    let unsupported = select_request(BUCKET, "out/", "aws:kms").validate(&ctx, objects.clone()).await.failure();
    assert!(s3lite_errkit::find::<_, NotImplemented>(&unsupported).is_some());
}

fn head(target: &str) -> ReqHead {
    let mut headers = ::http::HeaderMap::new();
    headers.insert(::http::header::HOST, "127.0.0.1:9000".parse().unwrap());
    ReqHead::new(&::http::Method::POST, &target.parse().unwrap(), &headers, "10.0.0.1:1", false)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_of_a_restore_request_must_exist_as_a_form_and_in_a_versioned_bucket() {
    let server = server_with_bucket("rst-options").await;
    let ctx = Ctx::background();
    let buckets = &server.app.buckets;

    let none = post_restore_opts(buckets, &ctx, &head("/docs/obj?restore"), BUCKET, "obj").await.unwrap();
    assert!(none.version_id.is_empty() && !none.versioned && !none.version_suspended);
    let null = post_restore_opts(buckets, &ctx, &head("/docs/obj?restore&versionId=null"), BUCKET, "obj").await.unwrap();
    assert_eq!(null.version_id, "null");
    let broken = post_restore_opts(buckets, &ctx, &head("/docs/obj?restore&versionId=not-a-uuid"), BUCKET, "obj").await.err().expect("an invalid version is refused");
    assert!(s3lite_errkit::find::<_, InvalidVersionID>(&broken).is_some());
    let unversioned = post_restore_opts(buckets, &ctx, &head(&format!("/docs/obj?restore&versionId={VERSION}")), BUCKET, "obj").await.err().expect("a version of an unversioned bucket is refused");
    assert!(s3lite_errkit::find::<_, InvalidArgument>(&unversioned).is_some());
    assert!(unversioned.to_string().contains(VERSION) || format!("{unversioned:?}").contains(VERSION), "the message names the version: {unversioned:?}");

    let sys = metadata_sys(&server);
    sys.update(&ctx, BUCKET, BUCKET_VERSIONING_CONFIG, versioning_document("Enabled").into_bytes()).await.unwrap();
    let versioned = post_restore_opts(buckets, &ctx, &head(&format!("/docs/obj?restore&versionId={VERSION}")), BUCKET, "obj").await.unwrap();
    assert_eq!(versioned.version_id, VERSION);
    assert!(versioned.versioned && !versioned.version_suspended);
    sys.update(&ctx, BUCKET, BUCKET_VERSIONING_CONFIG, versioning_document("Suspended").into_bytes()).await.unwrap();
    let suspended = post_restore_opts(buckets, &ctx, &head(&format!("/docs/obj?restore&versionId={VERSION}")), BUCKET, "obj").await.unwrap();
    assert!(suspended.version_suspended && !suspended.versioned);
}

fn restored(expiry: &str, configure: impl FnOnce(&mut ObjectInfo)) -> ObjectInfo {
    let mut info = ObjectInfo {
        bucket: BUCKET.into(),
        name: "obj".into(),
        is_latest: true,
        mod_time: Timestamp::from_unix(946_684_800, 0).unwrap(),
        restore_expires: Timestamp::parse_rfc3339(expiry).unwrap(),
        transitioned_object: TransitionedObject { status: lifecycle::TRANSITION_COMPLETE.to_string(), tier: "WARM".into(), ..Default::default() },
        user_defined: [("x-amz-restore".to_string(), completed_restore_obj(Timestamp::parse_rfc3339(expiry).unwrap()).string())].into_iter().collect(),
        ..Default::default()
    };
    configure(&mut info);
    info
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restored_copy_expires_when_its_own_deadline_has_passed_on_a_completed_transition() {
    let ctx = Ctx::background();
    let document = format!(r#"<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>36500</Days></Expiration></Rule></LifecycleConfiguration>"#);
    let config = lifecycle::parse_lifecycle_config(document.as_bytes()).unwrap();
    let retention = lock::Retention::default();
    let expires = |info: ObjectInfo| {
        let (config, retention) = (config.clone(), retention.clone());
        let ctx = ctx.clone();
        async move { restored_copy_expires(&ctx, &config, retention, None, &info).await }
    };
    assert!(expires(restored("2001-01-01T00:00:00Z", |_| {})).await);
    assert!(!expires(restored("2999-01-01T00:00:00Z", |_| {})).await, "the deadline has not passed");
    assert!(!expires(restored("2001-01-01T00:00:00Z", |info| info.transitioned_object.status = String::new())).await);
    assert!(!expires(restored("2001-01-01T00:00:00Z", |info| info.restore_ongoing = true)).await);
    assert!(!expires(restored("2001-01-01T00:00:00Z", |info| { info.user_defined.insert("x-amz-restore".into(), "garbage".into()); })).await, "an unreadable restore header");
    assert!(!expires(restored("2001-01-01T00:00:00Z", |info| { info.user_defined.insert("x-amz-restore".into(), "ongoing-request=\"true\"".into()); })).await, "a restore that is still running");
    // no restore deadline at all: nothing of the restored copy expires
    assert!(!expires(ObjectInfo { restore_expires: Timestamp::zero(), ..restored("2001-01-01T00:00:00Z", |_| {}) }).await);
}
