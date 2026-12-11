use super::*;

#[tokio::test]
async fn retention_and_legal_hold_refuse_malformed_version_ids_before_reading_the_object() {
    const VERSION: &str = "yesterday";
    const RETENTION_URI: &str = "/records/archive?retention&versionId=yesterday";
    const HOLD_URI: &str = "/records/archive?legal-hold&versionId=yesterday";
    let (get_retention, read_retention, retention_events) = request(
        "GetObjectRetention", Method::GET, RETENTION_URI, HeaderMap::new(),
        GetObjectRetentionInput { bucket: BUCKET.into(), key: KEY.into(), version_id: Some(VERSION.into()), ..Default::default() },
        ObjectInfo::default(),
    );
    let (get_hold, read_hold, hold_events) = request(
        "GetObjectLegalHold", Method::GET, HOLD_URI, HeaderMap::new(),
        GetObjectLegalHoldInput { bucket: BUCKET.into(), key: KEY.into(), version_id: Some(VERSION.into()), ..Default::default() },
        ObjectInfo::default(),
    );
    let retention = b"<Retention/>";
    let (mut put_retention, update_retention, retention_updates) = request(
        "PutObjectRetention", Method::PUT, RETENTION_URI,
        headers(&[("content-md5", &STANDARD.encode(Md5::digest(retention)))]),
        PutObjectRetentionInput {
            bucket: BUCKET.into(), key: KEY.into(), version_id: Some(VERSION.into()),
            retention: Some(ObjectLockRetention { mode: None, retain_until_date: None }),
            ..Default::default()
        },
        ObjectInfo::default(),
    );
    put_retention.extensions.insert(RawBody(Bytes::from_static(retention)));
    authorize_as_owner(&put_retention);
    let hold = b"<LegalHold><Status>ON</Status></LegalHold>";
    let (mut put_hold, update_hold, hold_updates) = request(
        "PutObjectLegalHold", Method::PUT, HOLD_URI,
        headers(&[("content-md5", &STANDARD.encode(Md5::digest(hold)))]),
        PutObjectLegalHoldInput {
            bucket: BUCKET.into(), key: KEY.into(), version_id: Some(VERSION.into()),
            legal_hold: Some(ObjectLockLegalHold { status: Some(ObjectLockLegalHoldStatus::from_static("ON")) }),
            ..Default::default()
        },
        ObjectInfo::default(),
    );
    put_hold.extensions.insert(RawBody(Bytes::from_static(hold)));

    let outcomes = [
        (Adapter.get_object_retention(get_retention).await.unwrap_err(), read_retention, retention_events, &[][..]),
        (Adapter.get_object_legal_hold(get_hold).await.unwrap_err(), read_hold, hold_events, &[][..]),
        (Adapter.put_object_retention(put_retention).await.unwrap_err(), update_retention, retention_updates, &["get_bucket_info records"][..]),
        (Adapter.put_object_legal_hold(put_hold).await.unwrap_err(), update_hold, hold_updates, &["get_bucket_info records"][..]),
    ];
    for (error, objects, notifier, calls) in outcomes {
        assert_eq!(error.code(), &s3s::S3ErrorCode::InvalidArgument, "{error}");
        assert_eq!(objects.asked(), calls);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn get_retention_reports_the_stored_mode_and_date() {
    let until = "2099-02-01T00:00:00Z";
    let object = ObjectInfo {
        user_defined: HashMap::from([
            (xhttp::AMZ_OBJECT_LOCK_MODE.to_string(), "COMPLIANCE".into()),
            (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_string(), until.into()),
        ]),
        ..Default::default()
    };
    let (request, objects, notifier) = request(
        "GetObjectRetention",
        Method::GET,
        "/records/archive?retention",
        HeaderMap::new(),
        GetObjectRetentionInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            ..Default::default()
        },
        object,
    );

    let retention = Adapter
        .get_object_retention(request)
        .await
        .unwrap()
        .output
        .retention
        .unwrap();

    assert_eq!(retention.mode.unwrap().as_str(), "COMPLIANCE");
    assert_eq!(
        retention.retain_until_date,
        Some(ts(&Timestamp::parse_rfc3339(until).unwrap()))
    );
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_ACCESSED_GET_RETENTION)]
    );
}

#[tokio::test]
async fn get_retention_of_a_missing_object_reports_no_such_key() {
    use s3lite_types::cmd::ObjectNotFound;

    let (request, objects, notifier) = request(
        "GetObjectRetention",
        Method::GET,
        "/records/archive?retention",
        HeaderMap::new(),
        GetObjectRetentionInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
        ObjectInfo::default(),
    );
    *objects.object_info_error.lock() = Some(ObjectNotFound {
        bucket: BUCKET.into(), object: KEY.into(), ..Default::default()
    }.into());

    let error = Adapter.get_object_retention(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::NoSuchKey);
    assert_eq!(objects.asked(), ["get_object_info records archive"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn put_retention_requires_an_existing_bucket_with_object_lock() {
    use s3lite_types::cmd::BucketNotFound;

    const UNTIL: &str = "2099-03-01T00:00:00Z";
    let document = format!("<Retention><Mode>GOVERNANCE</Mode><RetainUntilDate>{UNTIL}</RetainUntilDate></Retention>");
    let digest = STANDARD.encode(Md5::digest(document.as_bytes()));
    for missing_bucket in [true, false] {
        let (mut request, objects, notifier) = request(
            "PutObjectRetention",
            Method::PUT,
            "/records/archive?retention",
            headers(&[("content-md5", &digest)]),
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
        request.extensions.insert(RawBody(Bytes::copy_from_slice(document.as_bytes())));
        authorize_as_owner(&request);
        let state = crate::ctx::Prepared::of(&request.extensions).state;
        state.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ScriptMetadata {
            object_lock_retention: Some(objectlock::Retention::default()),
            ..Default::default()
        })));
        if missing_bucket {
            *objects.bucket_info_error.lock() = Some(BucketNotFound { bucket: BUCKET.into(), ..Default::default() }.into());
        }

        let error = Adapter.put_object_retention(request).await.unwrap_err();

        let code = if missing_bucket {
            s3s::S3ErrorCode::NoSuchBucket
        } else {
            crate::errors::from_code(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION).code().clone()
        };
        assert_eq!(error.code(), &code);
        assert_eq!(objects.asked(), ["get_bucket_info records"]);
        assert!(objects.updated_object_metadata.lock().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn get_legal_hold_distinguishes_off_from_a_missing_hold() {
    for stored in [None, Some("OFF")] {
        let mut object = ObjectInfo::default();
        if let Some(stored) = stored {
            object
                .user_defined
                .insert(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_string(), stored.into());
        }
        let (request, objects, notifier) = request(
            "GetObjectLegalHold",
            Method::GET,
            "/records/archive?legal-hold",
            HeaderMap::new(),
            GetObjectLegalHoldInput {
                bucket: BUCKET.into(),
                key: KEY.into(),
                ..Default::default()
            },
            object,
        );

        let response = Adapter.get_object_legal_hold(request).await;

        match stored {
            Some(status) => {
                let hold = response.unwrap().output.legal_hold.unwrap();
                assert_eq!(hold.status.unwrap().as_str(), status);
                assert_eq!(
                    *notifier.calls.lock(),
                    [format!("deliver_entry {}", event::OBJECT_ACCESSED_GET_LEGAL_HOLD)]
                );
            }
            None => {
                assert_eq!(
                    response.unwrap_err().code(),
                    crate::errors::from_code(ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION).code()
                );
                assert!(notifier.calls.lock().is_empty());
            }
        }
        assert_eq!(objects.asked(), ["get_object_info records archive"]);
    }
}

#[tokio::test]
async fn a_wrong_digest_prevents_a_decoded_retention_or_legal_hold_from_being_written() {
    let other_digest = STANDARD.encode(Md5::digest(b"different XML"));
    let (mut retention, objects, notifier) = request(
        "PutObjectRetention",
        Method::PUT,
        "/records/archive?retention",
        headers(&[("content-md5", &other_digest)]),
        PutObjectRetentionInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            retention: Some(ObjectLockRetention::default()),
            ..Default::default()
        },
        ObjectInfo::default(),
    );
    retention.extensions.insert(RawBody(Bytes::from_static(b"<Retention/>")));
    authorize_as_owner(&retention);

    let error = Adapter.put_object_retention(retention).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::BadDigest);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());

    let (mut legal_hold, objects, notifier) = request(
        "PutObjectLegalHold",
        Method::PUT,
        "/records/archive?legal-hold",
        headers(&[("content-md5", &other_digest)]),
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
    legal_hold.extensions.insert(RawBody(Bytes::from_static(b"<LegalHold><Status>ON</Status></LegalHold>")));

    let error = Adapter.put_object_legal_hold(legal_hold).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::BadDigest);
    assert_eq!(objects.asked(), ["get_bucket_info records"]);
    assert!(notifier.calls.lock().is_empty());
}
