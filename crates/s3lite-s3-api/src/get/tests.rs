use super::*;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, StoredObject, headers, request_with_notifier,
};
use crate::s3::Adapter;
use bytes::Bytes;
use futures::StreamExt;
use http::{Method, StatusCode};
use s3lite_services::internal::event;
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectInfo;
use s3s::dto::GetObjectInput;
use s3s::{S3, S3ErrorCode};
use tokio::sync::mpsc;

#[tokio::test]
async fn a_read_that_fails_at_once_is_an_error() {
    let (sender, receiver) = mpsc::channel(4);
    sender
        .send(Err(std::io::Error::other("insufficient read quorum")))
        .await
        .unwrap();
    assert!(after_first_block(receiver).await.is_err());
}

#[tokio::test]
async fn the_first_block_stays_in_front_of_the_rest() {
    let (sender, receiver) = mpsc::channel(4);
    sender.send(Ok(Bytes::from_static(b"ab"))).await.unwrap();
    sender.send(Err(std::io::Error::other("lost shard"))).await.unwrap();
    drop(sender);
    let items: Vec<_> = after_first_block(receiver).await.unwrap().collect().await;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].as_ref().unwrap(), &Bytes::from_static(b"ab"));
    let error = items[1].as_ref().unwrap_err();
    assert_eq!(error.to_string(), "lost shard");
}

#[tokio::test]
async fn an_empty_object_is_an_empty_stream() {
    let (sender, receiver) = mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    drop(sender);
    assert_eq!(after_first_block(receiver).await.unwrap().count().await, 0);
}

fn stored() -> StoredObject {
    let data = b"abcde".to_vec();
    StoredObject {
        info: ObjectInfo {
            bucket: "bucket".into(),
            name: "key".into(),
            size: data.len() as i64,
            mod_time: Timestamp::from_unix(1_700_000_000, 0).unwrap(),
            e_tag: "ab1234".into(),
            content_type: "text/plain".into(),
            ..Default::default()
        },
        data,
    }
}

#[tokio::test]
async fn get_only_reveals_retention_legal_hold_and_tag_count_to_readers_allowed_to_see_them() {
    use s3lite_services::internal::http as xhttp;
    use s3lite_services::pkg::policy;

    for can_read_metadata in [true, false] {
        let mut object = stored();
        object.info.user_tags = "project=archive".into();
        object.info.user_defined.extend([
            (xhttp::AMZ_OBJECT_LOCK_MODE.to_ascii_lowercase(), "GOVERNANCE".into()),
            (
                xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_ascii_lowercase(),
                "2099-01-01T00:00:00Z".into(),
            ),
            (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD.to_ascii_lowercase(), "ON".into()),
        ]);
        let mut allowed = vec![policy::GET_OBJECT_ACTION];
        if can_read_metadata {
            allowed.extend([
                policy::GET_OBJECT_RETENTION_ACTION,
                policy::GET_OBJECT_LEGAL_HOLD_ACTION,
                policy::GET_OBJECT_TAGGING_ACTION,
            ]);
        }
        let (request, _, _, _) = request_with_notifier(
            "GetObject",
            ("bucket", "key"),
            Method::GET,
            "/bucket/key",
            headers(&[]),
            GetObjectInput {
                bucket: "bucket".into(),
                key: "key".into(),
                ..Default::default()
            },
            ScriptedObjects {
                stored_object: Some(object),
                ..Default::default()
            },
            ScriptPolicy {
                only: Some(allowed),
                ..Default::default()
            },
            ScriptMetadata::default(),
            ScriptNotifier::default(),
        );

        let reply = Adapter.get_object(request).await.unwrap();

        for (name, value) in [
            (xhttp::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"),
            (xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2099-01-01T00:00:00Z"),
            (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON"),
            (xhttp::AMZ_TAG_COUNT, "1"),
        ] {
            let shown = reply.headers.get(name).and_then(|value| value.to_str().ok());
            assert_eq!(shown, can_read_metadata.then_some(value), "{name}");
        }
        let mut data = reply.output.body.unwrap();
        assert_eq!(data.next().await.unwrap().unwrap(), Bytes::from_static(b"abcde"));
        assert!(data.next().await.is_none());
    }
}

#[tokio::test]
async fn a_signed_replica_read_streams_the_object_without_a_client_access_event() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::internal::http as xhttp;
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    let (template, objects, _, notifier) = request_with_notifier(
        "GetObject",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key",
        headers(&[]),
        (),
        ScriptedObjects {
            stored_object: Some(stored()),
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&template.extensions).state;
    let request = signed_peer_request(
        state,
        SignRequest {
            method: "GET".into(),
            host: "s3.example".into(),
            path: "/bucket/key".into(),
            headers: vec![(xhttp::SRV_SOURCE_REPLICATION_REQUEST.into(), "true".into())],
            ..Default::default()
        },
        Bytes::new(),
    );

    let response = crate::stack::build(state, crate::front::service(state))
        .oneshot(request)
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert_eq!(body.as_ref(), b"abcde");
    assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn get_streams_exactly_the_requested_range_and_announces_the_read() {
    let script = ScriptedObjects {
        stored_object: Some(stored()),
        ..Default::default()
    };
    let input = GetObjectInput {
        bucket: "bucket".into(),
        key: "key".into(),
        ..Default::default()
    };
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObject",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key",
        headers(&[("range", "bytes=1-3")]),
        input,
        script,
        ScriptPolicy::default(),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );

    let response = get_object(request).await.unwrap();

    assert_eq!(response.status, Some(StatusCode::PARTIAL_CONTENT));
    assert_eq!(response.output.content_length, Some(3));
    assert_eq!(response.output.content_range.as_deref(), Some("bytes 1-3/5"));
    assert_eq!(response.headers[http::header::ETAG], "\"ab1234\"");
    let mut body = response.output.body.unwrap();
    assert_eq!(body.next().await.unwrap().unwrap(), Bytes::from_static(b"bcd"));
    assert!(body.next().await.is_none());
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_ACCESSED_GET)]
    );
    assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
}

#[tokio::test]
async fn get_returns_the_conditional_verdict_from_the_object_layer_callback() {
    let script = ScriptedObjects {
        stored_object: Some(stored()),
        ..Default::default()
    };
    let input = GetObjectInput {
        bucket: "bucket".into(),
        key: "key".into(),
        ..Default::default()
    };
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObject",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key",
        headers(&[("if-match", "\"old-etag\"")]),
        input,
        script,
        ScriptPolicy::default(),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );

    let error = get_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::PreconditionFailed);
    assert_eq!(error.headers().unwrap()[http::header::ETAG], "\"ab1234\"");
    assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_storage_read_failure_closes_the_reader_and_prevents_an_access_event() {
    for bytes in [0, 2] {
        let script = ScriptedObjects {
            stored_object: Some(stored()),
            read_error_after: Some(bytes),
            ..Default::default()
        };
        let input = GetObjectInput {
            bucket: "bucket".into(),
            key: "key".into(),
            ..Default::default()
        };
        let (request, objects, _, notifier) = request_with_notifier(
            "GetObject",
            ("bucket", "key"),
            Method::GET,
            "/bucket/key",
            headers(&[]),
            input,
            script,
            ScriptPolicy::default(),
            ScriptMetadata::default(),
            ScriptNotifier::default(),
        );

        let response = Adapter.get_object(request).await;

        if bytes == 0 {
            assert_eq!(response.unwrap_err().code(), &S3ErrorCode::InternalError);
        } else {
            let mut body = response.unwrap().output.body.unwrap();
            assert_eq!(body.next().await.unwrap().unwrap(), Bytes::from_static(b"ab"));
            assert!(body.next().await.unwrap().is_err());
            assert!(body.next().await.is_none());
        }
        tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified())
            .await
            .unwrap();
        assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn get_rejects_managed_encryption_write_headers_before_reading_storage() {
    for algorithm in ["AES256", "aws:kms"] {
        let (request, objects, _, notifier) = request_with_notifier(
            "GetObject",
            ("bucket", "key"),
            Method::GET,
            "/bucket/key",
            headers(&[("x-amz-server-side-encryption", algorithm)]),
            GetObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
            ScriptedObjects { stored_object: Some(stored()), ..Default::default() },
            ScriptPolicy::default(),
            ScriptMetadata::default(),
            ScriptNotifier::default(),
        );

        let error = Adapter.get_object(request).await.unwrap_err();

        assert_eq!(error.code().as_str(), "BadRequest");
        assert_eq!(error.status_code(), Some(StatusCode::BAD_REQUEST));
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn an_abandoned_get_closes_the_reader_without_announcing_a_completed_read() {
    let mut object = stored();
    // More than the response pump can buffer before the client drops the body.
    object.data = vec![b'x'; 1024 * 1024];
    object.info.size = object.data.len() as i64;
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObject",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key",
        headers(&[]),
        GetObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
        ScriptedObjects { stored_object: Some(object), ..Default::default() },
        ScriptPolicy::default(),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );

    let response = Adapter.get_object(request).await.unwrap();
    assert_eq!(response.output.content_length, Some(1024 * 1024));
    let mut body = response.output.body.unwrap();
    assert!(!body.next().await.unwrap().unwrap().is_empty());
    drop(body);

    tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified())
        .await
        .unwrap();
    assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn get_returns_the_plain_etag_and_sse_header_for_a_managed_encrypted_object() {
    use crate::ctx::Prepared;
    use md5::{Digest, Md5};
    use s3lite_services::cmd::{AppState, ObjectInfoEncRange, SealRequest, new_encrypt_metadata_with};
    use s3lite_services::internal::{crypto, kms};
    use std::sync::Arc;

    let key: Arc<kms::KMS> = Arc::from(kms::new_builtin("archive-key", &[49; 32]).unwrap());
    let fixture = AppState::new();
    *fixture.cells.cfg.kms.write() = Some(Arc::clone(&key));
    let mut object = stored();
    let checksum = Md5::digest(&object.data);
    let object_key = new_encrypt_metadata_with(
        fixture.host_ports(),
        SealRequest {
            kind: Some(&crypto::S3),
            key_id: "",
            key: &[],
            bucket: "bucket",
            object: "key",
            crypto_ctx: Default::default(),
        },
        &mut object.info.user_defined,
    )
    .await
    .unwrap();
    object.info.e_tag = hex::encode(object_key.seal_e_tag(&checksum));
    object.info.size = object.info.encrypted_size();
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObject",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key",
        headers(&[]),
        GetObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
        ScriptedObjects { stored_object: Some(object), ..Default::default() },
        ScriptPolicy::default(),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );
    *Prepared::of(&request.extensions).state.cells.cfg.kms.write() = Some(key);

    let response = Adapter.get_object(request).await.unwrap();

    assert_eq!(response.output.content_length, Some(5));
    assert_eq!(response.headers["x-amz-server-side-encryption"], "AES256");
    assert_eq!(response.headers[http::header::ETAG], format!("\"{}\"", hex::encode(checksum)));
    let mut body = response.output.body.unwrap();
    assert_eq!(body.next().await.unwrap().unwrap(), Bytes::from_static(b"abcde"));
    assert!(body.next().await.is_none());
    assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_ACCESSED_GET)]);
}

#[tokio::test]
async fn get_of_a_customer_encrypted_object_requires_the_customer_key() {
    use s3lite_services::cmd::{AppState, ObjectInfoEncRange, SealRequest, new_encrypt_metadata_with};
    use s3lite_services::internal::crypto;

    let fixture = AppState::new();
    let mut object = stored();
    new_encrypt_metadata_with(
        fixture.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC),
            key_id: "",
            key: &[13; 32],
            bucket: "bucket",
            object: "key",
            crypto_ctx: Default::default(),
        },
        &mut object.info.user_defined,
    )
    .await
    .unwrap();
    object.info.size = object.info.encrypted_size();
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObject",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key",
        headers(&[]),
        GetObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
        ScriptedObjects { stored_object: Some(object), ..Default::default() },
        ScriptPolicy::default(),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );

    let error = Adapter.get_object(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "InvalidRequest");
    assert!(error.message().unwrap().contains("correct parameters"));
    assert_eq!(error.status_code(), Some(StatusCode::BAD_REQUEST));
    assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn get_of_an_expired_object_closes_the_opened_reader_without_sending_its_body() {
    use crate::ctx::Prepared;
    use s3lite_ctx::Ctx;
    use s3lite_services::cmd::new_bucket_target_sys;
    use s3lite_services::internal::bucket::lifecycle;

    let xml: &[u8] = b"<LifecycleConfiguration><Rule><ID>expire</ID><Status>Enabled</Status>\
          <Filter><Prefix>key</Prefix></Filter><Expiration><Days>2</Days></Expiration></Rule></LifecycleConfiguration>";
    let config = lifecycle::parse_lifecycle_config(xml).unwrap();
    let mut object = stored();
    object.info.is_latest = true;
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObject",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key",
        headers(&[]),
        GetObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
        ScriptedObjects { stored_object: Some(object), ..Default::default() },
        ScriptPolicy::default(),
        ScriptMetadata {
            lifecycle: Some(config),
            object_lock_retention: Some(Default::default()),
            replication_missing: true,
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    let background = Ctx::background().child();
    background.cancel();
    state.repl.bucket_target_sys.svc_set(Some(new_bucket_target_sys(background, state)));

    let error = Adapter.get_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchKey);
    assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
    tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified())
        .await
        .unwrap();
}

#[tokio::test]
async fn get_closes_its_reader_if_a_lifecycle_prerequisite_cannot_be_loaded() {
    use crate::ctx::Prepared;
    use s3lite_services::internal::bucket::lifecycle;
    use std::sync::Arc;

    const XML: &[u8] = b"<LifecycleConfiguration><Rule><ID>expire</ID><Status>Enabled</Status>\
        <Filter><Prefix>key</Prefix></Filter><Expiration><Days>2</Days></Expiration></Rule></LifecycleConfiguration>";
    let config = lifecycle::parse_lifecycle_config(XML).unwrap();
    let mut object = stored();
    object.info.is_latest = true;
    for lock_read_fails in [true, false] {
        let (request, objects, metadata, notifier) = request_with_notifier(
            "GetObject", ("bucket", "key"), Method::GET, "/bucket/key", headers(&[]),
            GetObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
            ScriptedObjects {
                stored_object: Some(StoredObject { info: object.info.clone(), data: object.data.clone() }),
                ..Default::default()
            },
            ScriptPolicy::default(),
            ScriptMetadata {
                lifecycle: Some(config.clone()), object_lock_retention: Some(Default::default()),
                replication_error: (!lock_read_fails).then(|| "replication metadata read quorum lost".into()),
                ..Default::default()
            },
            ScriptNotifier::default(),
        );
        if lock_read_fails {
            let state = Prepared::of(&request.extensions).state;
            state.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ScriptMetadata {
                fail: Some("object lock metadata read quorum lost".into()), ..Default::default()
            })));
        }

        let error = Adapter.get_object(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::InternalError);
        assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
        assert_eq!(metadata.calls.lock().iter().any(|call| call == "get_replication_config"), !lock_read_fails);
        assert!(notifier.calls.lock().is_empty());
        tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified()).await.unwrap();
    }
}

#[tokio::test]
async fn get_applies_a_local_objects_tag_condition_before_sending_any_data() {
    assert_local_tags_deny_read(false).await;
}

#[tokio::test]
async fn get_checks_local_tags_when_the_reader_skips_the_precondition_callback() {
    assert_local_tags_deny_read(true).await;
}

async fn assert_local_tags_deny_read(skip_precondition: bool) {
    use crate::ctx::Prepared;
    use s3lite_services::cmd::new_policy_sys_over;
    use s3lite_services::pkg::policy;
    use std::sync::Arc;

    let policy = policy::parse_bucket_policy_config(
        br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},
            "Action":["s3:GetObject"],"Resource":["arn:aws:s3:::bucket/*"],
            "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"shared"}}}]}"#.as_slice(),
        "bucket",
    ).unwrap();
    let mut object = stored();
    object.info.user_tags = "classification=internal".into();
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObject",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key",
        headers(&[]),
        GetObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
        ScriptedObjects {
            stored_object: Some(object),
            skip_read_precondition: skip_precondition.into(),
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata { policy: Some(policy), ..Default::default() },
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    state.buckets.policy_sys.svc_set(Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys))));

    let error = Adapter.get_object(request).await.unwrap_err();

    assert_eq!(error.status_code(), Some(StatusCode::FORBIDDEN));
    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
    if skip_precondition {
        tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified()).await.unwrap();
    }
}

#[tokio::test]
async fn a_tag_condition_alone_does_not_reveal_a_missing_object() {
    use crate::ctx::Prepared;
    use s3lite_services::cmd::new_policy_sys_over;
    use s3lite_services::pkg::policy;
    use s3lite_types::cmd::ObjectNotFound;
    use std::sync::Arc;

    let policy = policy::parse_bucket_policy_config(
        br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},
            "Action":"s3:GetObject","Resource":"arn:aws:s3:::bucket/*",
            "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"shared"}}}]}"#.as_slice(),
        "bucket",
    ).unwrap();
    let (request, objects, _, notifier) = request_with_notifier(
        "GetObject", ("bucket", "key"), Method::GET, "/bucket/key", headers(&[]),
        GetObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
        ScriptedObjects {
            object_read_error: parking_lot::Mutex::new(Some(ObjectNotFound { bucket: "bucket".into(), object: "key".into(), ..Default::default() }.into())),
            ..Default::default()
        },
        ScriptPolicy::default(), ScriptMetadata { policy: Some(policy), ..Default::default() }, ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    state.buckets.policy_sys.svc_set(Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys))));

    let error = Adapter.get_object(request).await.unwrap_err();

    assert_eq!(error.status_code(), Some(StatusCode::FORBIDDEN));
    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["get_object_n_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_trusted_get_rejects_an_invalid_replication_marker_before_opening_the_object() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::internal::http as xhttp;
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    let (template, objects, _, notifier) = request_with_notifier(
        "GetObject", ("bucket", "key"), Method::GET, "/bucket/key", headers(&[]), (),
        ScriptedObjects { stored_object: Some(stored()), ..Default::default() },
        ScriptPolicy::default(), ScriptMetadata::default(), ScriptNotifier::default(),
    );
    let state = Prepared::of(&template.extensions).state;
    let request = signed_peer_request(
        state,
        SignRequest {
            method: "GET".into(),
            host: "s3.example".into(),
            path: "/bucket/key".into(),
            headers: vec![
                (xhttp::SRV_SOURCE_REPLICATION_REQUEST.into(), "true".into()),
                (xhttp::SRV_SOURCE_DELETE_MARKER.into(), "yes".into()),
            ],
            ..Default::default()
        },
        Bytes::new(),
    );

    let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let error = String::from_utf8_lossy(&body);
    assert!(error.contains("<Code>InvalidArgument</Code>"), "{error}");
    assert!(error.contains("value should be either &apos;true&apos; or &apos;false&apos;"), "{error}");
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}
