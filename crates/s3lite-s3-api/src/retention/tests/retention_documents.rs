use super::*;

pub(super) const BUCKET: &str = "records";
pub(super) const KEY: &str = "archive";

#[test]
fn a_request_with_no_retention_document_is_distinguished_from_an_empty_retention_element() {
    let missing = parse(None).unwrap_err();
    let clearing = parse(Some(&ObjectLockRetention { mode: None, retain_until_date: None })).unwrap();

    assert_eq!(missing.code(), &s3s::S3ErrorCode::MalformedXML);
    assert!(!clearing.mode.valid());
    assert!(clearing.retain_until_date.time.is_none());
}

pub(super) fn request<T>(
    api: &str,
    method: Method,
    path: &str,
    headers: HeaderMap,
    input: T,
    object: ObjectInfo,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let (request, objects, _, notifier) = request_with_notifier(
        api,
        (BUCKET, KEY),
        method,
        path,
        headers,
        input,
        ScriptedObjects {
            bucket: Some(BucketInfo::default()),
            object: Some(object),
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: Some(Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            object_lock_retention: Some(objectlock::Retention {
                lock_enabled: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    (request, objects, notifier)
}

pub(super) fn authorize_as_owner<T>(request: &S3Request<T>) {
    let prepared = crate::ctx::Prepared::of(&request.extensions);
    let state = prepared.state;
    let credentials = auth::create_credentials("fixture-root", "fixture-secret").unwrap();
    *state.iam.active_cred.write() = credentials.clone();
    *state.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(state)));
    let caller = logger::request_info(&prepared.ctx);
    caller.set_cred(credentials);
    caller.set_owner(true);
}

#[tokio::test]
async fn an_anonymous_retention_update_is_denied_before_storage_is_read() {
    const UNTIL: &str = "2099-03-01T00:00:00Z";
    let xml = format!("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>{UNTIL}</RetainUntilDate></Retention>");
    let (mut request, objects, notifier) = request(
        "PutObjectRetention",
        Method::PUT,
        "/records/archive?retention",
        headers(&[("content-md5", &STANDARD.encode(Md5::digest(xml.as_bytes())))]),
        PutObjectRetentionInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            retention: Some(ObjectLockRetention {
                mode: Some(ObjectLockRetentionMode::from_static("GOVERNANCE")),
                retain_until_date: Some(ts(&Timestamp::parse_rfc3339(UNTIL).unwrap())),
            }),
            ..Default::default()
        },
        ObjectInfo::default(),
    );
    request.extensions.insert(RawBody(Bytes::from(xml)));

    let error = Adapter.put_object_retention(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_retention_change_passes_pending_replication_to_storage_for_a_matching_version() {
    use s3lite_ctx::Ctx;
    use s3lite_services::cmd::new_bucket_target_sys;

    const ARN: &str = "arn:s3lite:replication:us-east-1:records-peer:backup";
    const VERSION: &str = "97c2cb5e-9c50-4ff6-adc9-6af663355201";
    let xml = format!(
        "<ReplicationConfiguration><Role>{ARN}</Role><Rule><ID>archive-rule</ID><Status>Enabled</Status>\
         <Priority>1</Priority><Filter><Prefix>archive</Prefix></Filter>\
         <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication>\
         <Destination><Bucket>{ARN}</Bucket></Destination></Rule></ReplicationConfiguration>"
    );
    let config = replication::parse_config(&mut xml.as_bytes()).unwrap();
    let (request, _, _) = request(
        "PutObjectRetention",
        Method::PUT,
        "/records/archive?retention",
        HeaderMap::new(),
        (),
        ObjectInfo::default(),
    );
    authorize_as_owner(&request);
    let context = Cx::of(&request);
    let background = Ctx::background().child();
    background.cancel();
    // Rules still mark the version pending when the replication client is temporarily unavailable.
    context.state.repl.bucket_target_sys.svc_set(Some(new_bucket_target_sys(background, context.state)));
    context.state.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(ScriptMetadata {
        replication: Some(config),
        ..Default::default()
    })));
    let who = caller(&context);
    let target = Target::open(context, BUCKET, KEY).await.unwrap();
    let retention = parse(Some(&ObjectLockRetention {
        mode: Some(ObjectLockRetentionMode::from_static("GOVERNANCE")),
        retain_until_date: Some(ts(&Timestamp::parse_rfc3339("2099-03-01T00:00:00Z").unwrap())),
    })).unwrap();
    let evaluate = retention_fn(&target, retention, who);
    let current = ObjectInfo {
        bucket: BUCKET.into(),
        name: KEY.into(),
        version_id: VERSION.into(),
        size: 24,
        mod_time: Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        ..Default::default()
    };

    let (updated, decision, error) = evaluate(current, None).await;

    assert!(error.is_none(), "{error:?}");
    assert_eq!(updated.version_id, VERSION);
    assert!(decision.targets_map[ARN].replicate);
    let metadata = updated.user_defined;
    assert_eq!(metadata[&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_STATUS}")], format!("{ARN}=PENDING;"));
    for key in [OBJECT_LOCK_RETENTION_TIMESTAMP, REPLICATION_TIMESTAMP] {
        let timestamp = &metadata[&format!("{RESERVED_METADATA_PREFIX_LOWER}{key}")];
        assert!(!Timestamp::parse_rfc3339(timestamp).unwrap().is_zero());
    }
}

#[tokio::test]
async fn an_unrecognized_legal_hold_status_does_not_change_the_object() {
    const XML: &[u8] = b"<LegalHold><Status>ACTIVE</Status></LegalHold>";
    let (mut request, objects, notifier) = request(
        "PutObjectLegalHold",
        Method::PUT,
        "/records/archive?legal-hold",
        headers(&[("content-md5", &STANDARD.encode(Md5::digest(XML)))]),
        PutObjectLegalHoldInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            legal_hold: Some(ObjectLockLegalHold {
                status: Some(ObjectLockLegalHoldStatus::from_static("ACTIVE")),
            }),
            ..Default::default()
        },
        ObjectInfo::default(),
    );
    request.extensions.insert(RawBody(Bytes::from_static(XML)));

    let error = Adapter.put_object_legal_hold(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedXML);
    assert_eq!(objects.asked(), ["get_bucket_info records"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_legal_hold_write_cannot_succeed_before_bucket_and_metadata_checks() {
    use s3lite_types::cmd::{BucketNotFound, InsufficientWriteQuorum};
    use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_WRITE;

    const XML: &[u8] = b"<LegalHold><Status>ON</Status></LegalHold>";
    let digest = STANDARD.encode(Md5::digest(XML));
    for (missing, lock_enabled) in [(true, true), (false, false), (false, true)] {
        let (mut request, objects, notifier) = request(
            "PutObjectLegalHold", Method::PUT, "/records/archive?legal-hold",
            headers(&[("content-md5", &digest)]),
            PutObjectLegalHoldInput {
                bucket: BUCKET.into(),
                key: KEY.into(),
                legal_hold: Some(ObjectLockLegalHold {
                    status: Some(ObjectLockLegalHoldStatus::from_static("ON")),
                }),
                ..Default::default()
            },
            ObjectInfo::default(),
        );
        request.extensions.insert(RawBody(Bytes::from_static(XML)));
        let state = crate::ctx::Prepared::of(&request.extensions).state;
        state.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ScriptMetadata {
            object_lock_retention: Some(objectlock::Retention { lock_enabled, ..Default::default() }),
            ..Default::default()
        })));
        if missing {
            *objects.bucket_info_error.lock() = Some(BucketNotFound { bucket: BUCKET.into(), ..Default::default() }.into());
        }
        *objects.object_metadata_error.lock() = Some(InsufficientWriteQuorum::default().into());

        let error = Adapter.put_object_legal_hold(request).await.unwrap_err();

        let (expected, calls) = match (missing, lock_enabled) {
            (true, _) => (s3s::S3ErrorCode::NoSuchBucket, &["get_bucket_info records"][..]),
            (false, false) => (
                crate::errors::from_code(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION).code().clone(),
                &["get_bucket_info records"][..],
            ),
            (false, true) => (
                crate::errors::from_code(ERR_SLOW_DOWN_WRITE).code().clone(),
                &["get_bucket_info records", "put_object_metadata records archive"][..],
            ),
        };
        assert_eq!(error.code(), &expected);
        assert_eq!(objects.asked(), calls);
        assert!(objects.updated_object_metadata.lock().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn reading_the_legal_hold_of_a_missing_key_reports_no_such_key() {
    use s3lite_types::cmd::ObjectNotFound;

    let (request, objects, notifier) = request(
        "GetObjectLegalHold", Method::GET, "/records/archive?legal-hold", HeaderMap::new(),
        GetObjectLegalHoldInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
        ObjectInfo::default(),
    );
    *objects.object_info_error.lock() = Some(ObjectNotFound {
        bucket: BUCKET.into(), object: KEY.into(), ..Default::default()
    }.into());

    let error = Adapter.get_object_legal_hold(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::NoSuchKey);
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(notifier.calls.lock().is_empty());
}
