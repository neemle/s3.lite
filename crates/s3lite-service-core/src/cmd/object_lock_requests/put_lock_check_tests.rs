use super::*;
use ::http::{HeaderMap, Method, Uri, header::HeaderName};
use s3lite_bucket_rules::internal::bucket::versioning;
use s3lite_bucket_types::{BucketObjectLockQueries, BucketVersioningQueries};
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

struct BucketRetention(Option<objectlock::Retention>);
struct VersionedBucket {
    metadata_readable: bool,
}
s3lite_host_ports::impl_hub_any!(BucketRetention, VersionedBucket);

#[async_trait::async_trait]
impl BucketObjectLockQueries for BucketRetention {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<objectlock::Retention> {
        assert_eq!(bucket, "records");
        self.0.clone().ok_or_else(|| anyhow::anyhow!("cannot load bucket retention"))
    }
}

#[async_trait::async_trait]
impl BucketVersioningQueries for VersionedBucket {
    async fn enabled(&self, _: &str) -> bool { true }
    async fn prefix_enabled(&self, _: &str, _: &str) -> bool { true }
    async fn suspended(&self, _: &str) -> bool { false }
    async fn prefix_suspended(&self, _: &str, _: &str) -> bool { false }
    async fn get_value(&self, bucket: &str) -> anyhow::Result<versioning::Versioning> {
        assert_eq!(bucket, "records");
        if !self.metadata_readable {
            return Err(anyhow::anyhow!("cannot load bucket versioning"));
        }
        Ok(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() })
    }
}

fn request(query: &str, headers: &[(&str, &str)]) -> ReqHead {
    let uri = format!("/records/audit.log{query}").parse::<Uri>().unwrap();
    let mut head = HeaderMap::new();
    for (name, value) in headers {
        head.insert(HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&Method::PUT, &uri, &head, "192.0.2.85:9000", false)
}

fn apply_lock(app: &AppState, retention: Option<objectlock::Retention>) {
    *app.buckets.bucket_object_lock_sys.write() = Some(Arc::new(BucketRetention(retention)));
    *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(VersionedBucket { metadata_readable: true }));
}

#[tokio::test]
async fn deletion_uses_bucket_lock_and_versioning_metadata_and_refuses_unreadable_metadata() {
    use crate::cmd::check_bucket_delete_metadata;

    let app = AppState::new();
    let retention = objectlock::Retention {
        lock_enabled: true,
        mode: objectlock::RET_COMPLIANCE.clone(),
        validity: chrono::Duration::days(30),
    };
    apply_lock(&app, Some(retention.clone()));
    let (versioning, lock) = check_bucket_delete_metadata(&app.buckets, "records").await.unwrap();
    assert_eq!(versioning.unwrap().status, versioning::ENABLED);
    assert!(lock.lock_enabled);
    assert_eq!(lock.mode, retention.mode);
    assert_eq!(lock.validity, retention.validity);

    apply_lock(&app, None);
    let error = check_bucket_delete_metadata(&app.buckets, "records").await.err().unwrap();
    assert_eq!(error.to_string(), "cannot load bucket retention");

    apply_lock(&app, Some(retention));
    *app.buckets.bucket_versioning_sys.write() = Some(Arc::new(VersionedBucket { metadata_readable: false }));
    let error = check_bucket_delete_metadata(&app.buckets, "records").await.err().unwrap();
    assert_eq!(error.to_string(), "cannot load bucket versioning");
}

fn check<'a>(app: &'a AppState, ctx: &'a Ctx, head: &'a ReqHead, lookup: &'a GetObjectInfoFn) -> PutLockCheck<'a> {
    PutLockCheck {
        buckets: &app.buckets,
        ctx,
        request_head: head,
        bucket: "records",
        object: "audit.log",
        get_object_info_fn: lookup,
        retention_perm_err: ERR_NONE,
        legal_hold_perm_err: ERR_NONE,
        replica_trusted: false,
    }
}

fn unused_lookup() -> GetObjectInfoFn {
    Arc::new(|_, _, _, _| unreachable!("this request does not name an existing version"))
}

#[tokio::test]
async fn a_directory_marker_uses_the_null_version_unless_the_put_names_a_version() {
    let app = AppState::new();
    apply_lock(&app, Some(objectlock::Retention { lock_enabled: true, ..Default::default() }));
    let ctx = Ctx::background();
    let lookup = unused_lookup();
    let plain = request("", &[]);
    let explicit = request("?versionId=a9d640a2-c379-470d-acec-6c3560c1c51d", &[]);
    let malformed = request("?versionId=malformed", &[]);
    let mut check = check(&app, &ctx, &plain, &lookup);
    check.object = "folder/";
    assert_eq!(check.version_options().await.unwrap().version_id, NULL_VERSION_ID);
    check.request_head = &explicit;
    assert_eq!(check.version_options().await.unwrap().version_id, "a9d640a2-c379-470d-acec-6c3560c1c51d");
    check.request_head = &malformed;
    assert_eq!(check.run().await.err(), Some(ERR_INVALID_VERSION_ID));
}

#[tokio::test]
async fn overwrites_refuse_active_retention_and_keep_the_metadata_of_expired_retention() {
    let app = AppState::new();
    apply_lock(&app, Some(objectlock::Retention { lock_enabled: true, ..Default::default() }));
    let ctx = Ctx::background();
    let head = request("?versionId=a9d640a2-c379-470d-acec-6c3560c1c51d", &[]);
    for active in [true, false] {
        let date = if active { Timestamp::now() + chrono::Duration::days(1) } else { Timestamp::now() - chrono::Duration::days(1) };
        let until = date.to_rfc3339_nano();
        let lookup: GetObjectInfoFn = Arc::new(move |_, _, _, _| {
            let metadata = HashMap::from([
                (objectlock::AMZ_OBJECT_LOCK_MODE.to_owned(), "COMPLIANCE".to_owned()),
                (objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_owned(), until.clone()),
            ]);
            Box::pin(async move { Ok(ObjectInfo { user_defined: metadata, ..Default::default() }) })
        });
        let result = check(&app, &ctx, &head, &lookup).run().await;
        if active {
            assert_eq!(result.err(), Some(ERR_OBJECT_LOCKED));
        } else {
            let lock = result.unwrap();
            assert_eq!(lock.mode, *objectlock::RET_COMPLIANCE);
            assert_eq!(lock.retain_until.time, Some(date));
        }
    }
}

#[tokio::test]
async fn a_trusted_replica_accepts_retention_removal_and_rejects_an_unknown_mode() {
    let app = AppState::new();
    apply_lock(&app, Some(objectlock::Retention { lock_enabled: true, ..Default::default() }));
    let ctx = Ctx::background();
    let lookup = unused_lookup();
    let remove = request("", &[(xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get(), "2026-11-30T10:04:00Z")]);
    let malformed = request("", &[
        (objectlock::AMZ_OBJECT_LOCK_MODE, "unknown"),
        (objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2026-11-30T10:04:00Z"),
    ]);
    let mut check = check(&app, &ctx, &remove, &lookup);
    check.replica_trusted = true;
    let lock = check.run().await.unwrap();
    assert!(!lock.mode.valid() && lock.retain_until.time.is_none());
    check.request_head = &malformed;
    let error = anyhow::Error::new(objectlock::ObjectLockError::UnknownWORMModeDirective);
    assert_eq!(check.run().await.err(), Some(to_api_error_code(&ctx, error)));
}

#[tokio::test]
async fn a_bucket_without_object_lock_accepts_a_plain_put_and_refuses_lock_headers() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let lookup = unused_lookup();
    let plain = request("", &[]);
    let governed = request("", &[(objectlock::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")]);
    let held = request("", &[(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")]);
    apply_lock(&app, Some(objectlock::Retention::default()));

    let lock = check(&app, &ctx, &plain, &lookup).run().await.unwrap();
    assert!(!lock.mode.valid());
    assert!(lock.retain_until.time.is_none());
    for head in [&governed, &held] {
        assert_eq!(
            check(&app, &ctx, head, &lookup).run().await.err(),
            Some(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION),
        );
    }
    apply_lock(&app, None);
    assert_eq!(
        check(&app, &ctx, &plain, &lookup).run().await.err(),
        Some(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION),
    );
}

#[tokio::test]
async fn a_legal_hold_header_preserves_the_bucket_default_retention() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let lookup = unused_lookup();
    apply_lock(&app, Some(objectlock::Retention {
        lock_enabled: true,
        mode: objectlock::RET_GOVERNANCE.clone(),
        validity: chrono::Duration::days(7),
    }));
    let head = request("", &[(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")]);
    let before = Timestamp::now();
    let mut check = check(&app, &ctx, &head, &lookup);
    let lock = check.run().await.unwrap();
    let after = Timestamp::now();

    assert_eq!(lock.mode, *objectlock::RET_GOVERNANCE);
    assert_eq!(lock.legal_hold.status, *objectlock::LEGAL_HOLD_ON);
    let until = lock.retain_until.time.unwrap();
    assert!(until >= before + chrono::Duration::days(7) && until <= after + chrono::Duration::days(7));
    check.legal_hold_perm_err = ERR_ACCESS_DENIED;
    assert_eq!(check.run().await.err(), Some(ERR_ACCESS_DENIED));
    check.legal_hold_perm_err = ERR_NONE;
    check.retention_perm_err = ERR_ACCESS_DENIED;
    assert_eq!(check.run().await.err(), Some(ERR_ACCESS_DENIED));
}

#[tokio::test]
async fn invalid_legal_holds_are_rejected_and_valid_retention_requires_permission() {
    let app = AppState::new();
    apply_lock(&app, Some(objectlock::Retention { lock_enabled: true, ..Default::default() }));
    let ctx = Ctx::background();
    let lookup = unused_lookup();
    let invalid = request("", &[(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD, "sometimes")]);
    let error = objectlock::parse_object_lock_legal_hold_headers(&invalid.headers).err().unwrap();
    assert_eq!(check(&app, &ctx, &invalid, &lookup).run().await.err(), Some(to_api_error_code(&ctx, error)));

    let until = (Timestamp::now() + chrono::Duration::days(7)).to_rfc3339_nano();
    let governed = request("", &[
        (objectlock::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"),
        (objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, &until),
    ]);
    let mut request = check(&app, &ctx, &governed, &lookup);
    request.retention_perm_err = ERR_ACCESS_DENIED;
    assert_eq!(request.run().await.err(), Some(ERR_ACCESS_DENIED));
}

#[tokio::test]
async fn a_version_under_legal_hold_cannot_be_overwritten() {
    let app = AppState::new();
    apply_lock(&app, Some(objectlock::Retention { lock_enabled: true, ..Default::default() }));
    let version = "a9d640a2-c379-470d-acec-6c3560c1c51d";
    let head = request(&format!("?versionId={version}"), &[]);
    let lookup: GetObjectInfoFn = Arc::new(move |_, bucket, object, options| {
        assert_eq!(bucket, "records");
        assert_eq!(object, "audit.log");
        assert_eq!(options.version_id, version);
        Box::pin(async move {
            Ok(ObjectInfo {
                user_defined: HashMap::from([(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into())]),
                ..Default::default()
            })
        })
    });
    assert_eq!(check(&app, &Ctx::background(), &head, &lookup).run().await.err(), Some(ERR_OBJECT_LOCKED));
}

#[tokio::test]
async fn an_overwrite_can_start_when_the_requested_version_has_disappeared() {
    let app = AppState::new();
    let ctx = Ctx::background();
    apply_lock(&app, Some(objectlock::Retention { lock_enabled: true, ..Default::default() }));
    let head = request("?versionId=a9d640a2-c379-470d-acec-6c3560c1c51d", &[]);
    let missing: GetObjectInfoFn = Arc::new(|_, bucket, object, options| {
        Box::pin(async move {
            Err(VersionNotFound { bucket, object, version_id: options.version_id, ..Default::default() }.into())
        })
    });
    let lock = check(&app, &ctx, &head, &missing).run().await.unwrap();
    assert!(!lock.mode.valid());
    assert!(lock.retain_until.time.is_none());

    let offline: GetObjectInfoFn = Arc::new(|_, _, _, _| {
        Box::pin(async move { Err(ErasureError::ReadQuorum.into()) })
    });
    let expected = to_api_error_code(&ctx, anyhow::Error::new(ErasureError::ReadQuorum));
    assert_eq!(check(&app, &ctx, &head, &offline).run().await.err(), Some(expected));
}

#[tokio::test]
async fn a_replica_only_keeps_retention_it_received_from_its_source() {
    let app = AppState::new();
    apply_lock(&app, Some(objectlock::Retention {
        lock_enabled: true,
        mode: objectlock::RET_COMPLIANCE.clone(),
        validity: chrono::Duration::days(7),
    }));
    let ctx = Ctx::background();
    let unused = unused_lookup();
    let plain = request("", &[(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")]);
    let mut check = check(&app, &ctx, &plain, &unused);
    check.replica_trusted = true;
    let lock = check.run().await.unwrap();
    assert_eq!(lock.legal_hold.status, *objectlock::LEGAL_HOLD_ON);
    assert!(!lock.mode.valid());
    assert!(lock.retain_until.time.is_none());

    let until = Timestamp::now() + chrono::Duration::days(2);
    let until = until.to_rfc3339_nano();
    let retained = request("", &[
        (objectlock::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"),
        (objectlock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, &until),
    ]);
    check.request_head = &retained;
    let lock = check.run().await.unwrap();
    assert_eq!(lock.mode, *objectlock::RET_GOVERNANCE);
    assert_eq!(lock.retain_until.time, Some(Timestamp::parse_rfc3339(&until).unwrap()));
}

#[tokio::test]
async fn a_locked_bucket_refuses_a_partial_retention_header_from_an_ordinary_write() {
    let app = AppState::new();
    apply_lock(&app, Some(objectlock::Retention { lock_enabled: true, ..Default::default() }));
    let ctx = Ctx::background();
    let head = request("", &[(objectlock::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE")]);
    let unused = unused_lookup();
    let refused = check(&app, &ctx, &head, &unused).run().await.err().unwrap();
    let missing_date = anyhow::Error::new(objectlock::ObjectLockError::ObjectLockInvalidHeaders);
    assert_eq!(refused, to_api_error_code(&ctx, missing_date));
}

#[tokio::test]
async fn a_trusted_replica_can_relay_an_ordered_retention_removal() {
    let app = AppState::new();
    let ctx = Ctx::background();
    let lookup = unused_lookup();
    apply_lock(&app, Some(objectlock::Retention {
        lock_enabled: true,
        mode: objectlock::RET_GOVERNANCE.clone(),
        validity: chrono::Duration::days(7),
    }));
    let head = request("?versionId=a9d640a2-c379-470d-acec-6c3560c1c51d", &[
        (xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get(), "2024-01-02T03:04:05Z"),
        (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON"),
    ]);
    let mut check = check(&app, &ctx, &head, &lookup);
    check.replica_trusted = true;
    let lock = check.run().await.unwrap();
    assert!(!lock.mode.valid());
    assert!(lock.retain_until.time.is_none());
    assert_eq!(lock.legal_hold.status, *objectlock::LEGAL_HOLD_ON);
}
