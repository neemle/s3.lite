use super::*;

#[tokio::test]
async fn putting_legal_hold_updates_the_status_and_advances_its_timestamp() {
    const XML: &[u8] = b"<LegalHold><Status>ON</Status></LegalHold>";
    let skewed_clock = utc_now().timestamp() + 2 * 60 * 60;
    let old_revision = Timestamp::from_unix(skewed_clock, 0).unwrap().to_rfc3339_nano();
    let next_revision = Timestamp::from_unix(skewed_clock, 1).unwrap().to_rfc3339_nano();
    let key = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP}");
    let status_key = xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_lowercase();
    let object = ObjectInfo {
        user_defined: HashMap::from([(status_key.clone(), "OFF".into()), (key.clone(), old_revision)]),
        ..Default::default()
    };
    let input = PutObjectLegalHoldInput {
        bucket: BUCKET.into(),
        key: KEY.into(),
        legal_hold: Some(ObjectLockLegalHold {
            status: Some(ObjectLockLegalHoldStatus::from_static("ON")),
        }),
        ..Default::default()
    };
    let (mut request, objects, notifier) = request(
        "PutObjectLegalHold",
        Method::PUT,
        "/records/archive?legal-hold",
        headers(&[("content-md5", &STANDARD.encode(Md5::digest(XML)))]),
        input,
        object,
    );
    request.extensions.insert(RawBody(Bytes::from_static(XML)));

    Adapter.put_object_legal_hold(request).await.unwrap();

    assert_eq!(
        objects.asked(),
        ["get_bucket_info records", "put_object_metadata records archive"]
    );
    let updates = objects.updated_object_metadata.lock();
    assert_eq!(updates.len(), 1);
    let metadata = &updates[0].user_defined;
    assert_eq!(metadata[&status_key], "ON");
    assert_eq!(metadata[&key], next_revision);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_PUT_LEGAL_HOLD)]
    );
}

#[tokio::test]
async fn an_unexpired_compliance_retention_can_be_extended_but_cannot_be_shortened() {
    let current = "2099-02-01T00:00:00Z";
    for (date, extending) in [("2099-01-31T00:00:00Z", false), ("2099-02-02T00:00:00Z", true)] {
        let object = ObjectInfo {
            bucket: BUCKET.into(),
            name: KEY.into(),
            user_defined: HashMap::from([
                (xhttp::AMZ_OBJECT_LOCK_MODE.to_lowercase(), "COMPLIANCE".into()),
                (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_lowercase(), current.into()),
            ]),
            ..Default::default()
        };
        let until = Timestamp::parse_rfc3339(date).unwrap();
        let input = PutObjectRetentionInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            retention: Some(ObjectLockRetention {
                mode: Some(ObjectLockRetentionMode::from_static("COMPLIANCE")),
                retain_until_date: Some(ts(&until)),
            }),
            ..Default::default()
        };
        let body = format!("<Retention><Mode>COMPLIANCE</Mode><RetainUntilDate>{date}</RetainUntilDate></Retention>");
        let (mut request, objects, notifier) = request(
            "PutObjectRetention",
            Method::PUT,
            "/records/archive?retention",
            headers(&[("content-md5", &STANDARD.encode(Md5::digest(body.as_bytes())))]),
            input,
            object,
        );
        request.extensions.insert(RawBody(Bytes::from(body)));
        authorize_as_owner(&request);

        let response = Adapter.put_object_retention(request).await;

        assert_eq!(
            objects.asked(),
            ["get_bucket_info records", "put_object_metadata records archive"]
        );
        let updates = objects.updated_object_metadata.lock();
        if extending {
            response.unwrap();
            assert_eq!(updates.len(), 1);
            let stored = objectlock::get_object_retention_meta(&updates[0].user_defined);
            assert_eq!(stored.mode, *objectlock::RET_COMPLIANCE);
            assert_eq!(stored.retain_until_date.time, Some(until));
            assert_eq!(
                *notifier.calls.lock(),
                [format!("deliver_entry {}", event::OBJECT_CREATED_PUT_RETENTION)]
            );
        } else {
            assert_eq!(response.unwrap_err().code(), &s3s::S3ErrorCode::InvalidRequest);
            assert!(updates.is_empty());
            assert!(notifier.calls.lock().is_empty());
        }
    }
}

#[tokio::test]
async fn retention_is_unavailable_without_bucket_lock_or_stored_retention() {
    for locked in [false, true] {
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
            ObjectInfo::default(),
        );
        if !locked {
            let state = crate::ctx::Prepared::of(&request.extensions).state;
            state
                .buckets
                .bucket_object_lock_sys
                .svc_set(Some(Arc::new(ScriptMetadata {
                    object_lock_retention: Some(objectlock::Retention::default()),
                    ..Default::default()
                })));
        }

        let error = Adapter.get_object_retention(request).await.unwrap_err();

        if locked {
            assert_eq!(
                error.code(),
                crate::errors::from_code(ERR_NO_SUCH_OBJECT_LOCK_CONFIGURATION).code()
            );
            assert_eq!(objects.asked(), ["get_object_info records archive"]);
        } else {
            assert_eq!(
                error.code(),
                crate::errors::from_code(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION).code()
            );
            assert!(objects.asked().is_empty());
        }
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_retention_mode_without_a_date_is_rejected_before_storage() {
    const XML: &[u8] = b"<Retention><Mode>COMPLIANCE</Mode></Retention>";
    let input = PutObjectRetentionInput {
        bucket: BUCKET.into(),
        key: KEY.into(),
        retention: Some(ObjectLockRetention {
            mode: Some(ObjectLockRetentionMode::from_static("COMPLIANCE")),
            retain_until_date: None,
        }),
        ..Default::default()
    };
    let (mut request, objects, notifier) = request(
        "PutObjectRetention",
        Method::PUT,
        "/records/archive?retention",
        headers(&[("content-md5", &STANDARD.encode(Md5::digest(XML)))]),
        input,
        ObjectInfo::default(),
    );
    request.extensions.insert(RawBody(Bytes::from_static(XML)));

    let error = Adapter.put_object_retention(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedXML);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn an_empty_retention_document_clears_expired_retention_but_preserves_the_legal_hold() {
    const XML: &[u8] = b"<Retention/>";
    let hold = xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_lowercase();
    let mode = xhttp::AMZ_OBJECT_LOCK_MODE.to_lowercase();
    let date = xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_lowercase();
    let object = ObjectInfo {
        bucket: BUCKET.into(),
        name: KEY.into(),
        user_defined: HashMap::from([
            (hold.clone(), "ON".into()),
            (mode.clone(), "COMPLIANCE".into()),
            (date.clone(), "2020-02-01T00:00:00Z".into()),
        ]),
        ..Default::default()
    };
    let input = PutObjectRetentionInput {
        bucket: BUCKET.into(),
        key: KEY.into(),
        retention: Some(ObjectLockRetention::default()),
        ..Default::default()
    };
    let (mut request, objects, notifier) = request(
        "PutObjectRetention",
        Method::PUT,
        "/records/archive?retention",
        headers(&[("content-md5", &STANDARD.encode(Md5::digest(XML)))]),
        input,
        object,
    );
    request.extensions.insert(RawBody(Bytes::from_static(XML)));
    authorize_as_owner(&request);

    Adapter.put_object_retention(request).await.unwrap();

    let updates = objects.updated_object_metadata.lock();
    let [updated] = updates.as_slice() else {
        panic!("expected one metadata update")
    };
    assert!(updated.user_defined[&mode].is_empty());
    assert!(updated.user_defined[&date].is_empty());
    assert_eq!(updated.user_defined[&hold], "ON");
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_PUT_RETENTION)]
    );
}
