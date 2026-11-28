use crate::cmd::{ReqHead, RestoreObjectRequestValidate, eval_action_from_lifecycle_at, post_restore_opts,
    restored_copy_expires};
use crate::expiry_paths_tests::{KEY, app, object, tiered};
use crate::ilm_objects_tests::IlmObjects;
use s3lite_bucket_rules::internal::bucket::{encryption, lifecycle, object::lock, versioning};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{BucketNotFound, InvalidVersionID, NotImplemented};
use s3lite_types::reloc::ilm::{RestoreObjStatus, RestoreObjectRequest};
use std::sync::Arc;

fn select_request() -> RestoreObjectRequest {
    quick_xml::de::from_str(r#"<RestoreRequest><Type>SELECT</Type><SelectParameters>
        <Expression>SELECT * FROM S3Object</Expression><ExpressionType>SQL</ExpressionType>
        <InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization>
        </SelectParameters><OutputLocation><S3><BucketName>restore-output</BucketName><Prefix>reports/</Prefix>
        <Encryption><EncryptionType>AES256</EncryptionType></Encryption></S3></OutputLocation></RestoreRequest>"#)
        .unwrap()
}

#[tokio::test]
async fn a_regular_restore_needs_days_and_forbids_select_output_options() {
    let ctx = Ctx::background();
    let storage = Arc::new(IlmObjects::default());
    let mut request = RestoreObjectRequest { days: 3, ..Default::default() };
    request.validate(&ctx, storage.clone()).await.unwrap();
    request.days = 0;
    let error = request.validate(&ctx, storage.clone()).await.unwrap_err();
    assert!(error.to_string().contains("restoration days"));
    request.select_parameters = select_request().select_parameters;
    let error = request.validate(&ctx, storage.clone()).await.unwrap_err();
    assert!(error.to_string().contains("Select parameters"));
    request.select_parameters = None;
    request.output_location = select_request().output_location;
    let error = request.validate(&ctx, storage.clone()).await.unwrap_err();
    assert!(error.to_string().contains("OutputLocation required only for SELECT"));
    assert!(storage.bucket_lookups.lock().unwrap().is_empty());
}

#[tokio::test]
async fn select_restore_requires_parameters_and_output_instead_of_days() {
    let ctx = Ctx::background();
    let storage = Arc::new(IlmObjects::default());
    let mut request = select_request();
    request.validate(&ctx, storage.clone()).await.unwrap();
    request.days = 3;
    let error = request.validate(&ctx, storage.clone()).await.unwrap_err();
    assert!(error.to_string().contains("Days cannot"));
    request.days = 0;
    request.output_location = Default::default();
    let error = request.validate(&ctx, storage.clone()).await.unwrap_err();
    assert!(error.to_string().contains("OutputLocation required for SELECT"));
    request.select_parameters = None;
    let error = request.validate(&ctx, storage.clone()).await.unwrap_err();
    assert!(error.to_string().contains("SELECT restore request requires select parameters"));
    assert_eq!(*storage.bucket_lookups.lock().unwrap(), ["restore-output"]);
}

#[tokio::test]
async fn select_restore_checks_the_output_bucket_prefix_and_encryption() {
    let ctx = Ctx::background();
    let storage = Arc::new(IlmObjects::default());
    let mut request = select_request();
    request.output_location.s3.bucket_name = "removed-output".into();
    let error = request.validate(&ctx, storage.clone()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&error).is_some());
    request.output_location.s3.bucket_name = "restore-output".into();
    request.output_location.s3.prefix.clear();
    let error = request.validate(&ctx, storage.clone()).await.unwrap_err();
    assert!(error.to_string().contains("Prefix is a required parameter"));
    request.output_location.s3.prefix = "reports/".into();
    request.output_location.s3.encryption.encryption_type = encryption::Algorithm("aws:kms".into());
    let error = request.validate(&ctx, storage.clone()).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, NotImplemented>(&error).is_some());
}

#[tokio::test]
async fn restore_rejects_a_malformed_version_id_before_opening_the_object() {
    let (app, _) = app(versioning::ENABLED);
    let uri = "/archive/reports/old.csv?restore&versionId=not-a-uuid".parse::<http::Uri>().unwrap();
    let request = ReqHead::new(&http::Method::POST, &uri, &http::HeaderMap::new(), "", false);
    let result = post_restore_opts(&app.buckets, &Ctx::background(), &request, "archive", KEY).await;
    let error = result.err().unwrap();
    let invalid = s3lite_errkit::find::<_, InvalidVersionID>(&error).unwrap();
    assert_eq!((invalid.object.as_str(), invalid.version_id.as_str()), (KEY, "not-a-uuid"));
}

#[tokio::test]
async fn a_restored_copy_expires_only_after_a_completed_restore_with_a_valid_deadline() {
    let ctx = Ctx::background();
    let configure = lifecycle::Lifecycle::default();
    let lock = lock::Retention::default();
    assert!(!restored_copy_expires(&ctx, &configure, lock.clone(), None, &tiered()).await);
    let mut restored = tiered();
    restored.is_latest = true;
    restored.restore_expires = Timestamp::from_secs_nanos(1_700_000_000, 0);
    assert!(!restored_copy_expires(&ctx, &configure, lock.clone(), None, &restored).await);
    let status = RestoreObjStatus { ongoing: false, expiry: restored.restore_expires };
    restored.user_defined.insert("x-amz-restore".into(), status.string());
    assert!(restored_copy_expires(&ctx, &configure, lock, None, &restored).await);
}

fn policy(expiration: &str) -> lifecycle::Lifecycle {
    let xml = format!("<LifecycleConfiguration><Rule><ID>reports</ID><Status>Enabled</Status>\
        <Filter><Prefix>reports/</Prefix></Filter>{expiration}</Rule></LifecycleConfiguration>");
    lifecycle::parse_lifecycle_config(xml.as_bytes()).unwrap()
}

#[tokio::test]
async fn secondary_expiry_leaves_protected_objects_and_applies_the_due_action_otherwise() {
    let ctx = Ctx::background();
    let now = Timestamp::from_secs_nanos(1_800_000_000, 0);
    let config = policy(
        "<Expiration><Days>2</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>"
    );
    let old = s3lite_types::cmd::ObjectInfo { is_latest: true, ..object() };
    let locked = lock::Retention { lock_enabled: true, ..Default::default() };
    let event = eval_action_from_lifecycle_at(&ctx, config.clone(), locked, None, old.clone(), now).await;
    assert_eq!(event.action, lifecycle::NONE_ACTION);
    let event = eval_action_from_lifecycle_at(&ctx, config, lock::Retention::default(), None, old, now).await;
    assert_eq!(event.action, lifecycle::DELETE_ALL_VERSIONS_ACTION);
}

#[test]
fn a_version_legal_hold_is_used_only_when_the_bucket_has_object_lock() {
    use crate::cmd::version_expiry_blocked;
    let ctx = Ctx::background();
    let mut object = object();
    object.user_defined.insert(lock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into());
    assert!(!version_expiry_blocked(&ctx, &lock::Retention::default(), None, &object));
    let retention = lock::Retention { lock_enabled: true, ..Default::default() };
    assert!(version_expiry_blocked(&ctx, &retention, None, &object));
}
