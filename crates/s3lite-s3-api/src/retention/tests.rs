use super::*;
use crate::cfg_digest::RawBody;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::{HeaderMap, Method};
use md5::{Digest, Md5};
use s3lite_services::cmd::{AuthCtx, new_iam_handle};
use s3lite_services::internal::bucket::versioning::Versioning;
use s3lite_services::internal::logger;
use s3lite_time::Timestamp;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::replication::OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP;
use s3s::S3;
use s3s::dto::{GetObjectLegalHoldInput, ObjectLockLegalHold, ObjectLockLegalHoldStatus, PutObjectLegalHoldInput};
use std::collections::HashMap;

const BUCKET: &str = "records";
const KEY: &str = "archive";

#[test]
fn a_request_with_no_retention_document_is_distinguished_from_an_empty_retention_element() {
    let missing = parse(None).unwrap_err();
    let clearing = parse(Some(&ObjectLockRetention { mode: None, retain_until_date: None })).unwrap();

    assert_eq!(missing.code(), &s3s::S3ErrorCode::MalformedXML);
    assert!(!clearing.mode.valid());
    assert!(clearing.retain_until_date.time.is_none());
}

fn request<T>(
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

fn authorize_as_owner<T>(request: &S3Request<T>) {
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
