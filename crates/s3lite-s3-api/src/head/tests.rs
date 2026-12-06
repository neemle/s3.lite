use super::*;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use http::{Method, StatusCode};
use s3lite_services::internal::hash;
use s3lite_time::Timestamp;
use s3s::{S3, S3ErrorCode};
use std::sync::Arc;

fn request(
    request_headers: HeaderMap,
    object: Option<ObjectInfo>,
) -> (S3Request<HeadObjectInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    request_to("/bucket/key", request_headers, object)
}

fn request_to(
    uri: &str,
    request_headers: HeaderMap,
    object: Option<ObjectInfo>,
) -> (S3Request<HeadObjectInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let input = HeadObjectInput {
        bucket: "bucket".into(),
        key: "key".into(),
        ..Default::default()
    };
    let objects = ScriptedObjects {
        object,
        ..Default::default()
    };
    let (request, objects, _, notifier) = request_with_notifier(
        "HeadObject",
        ("bucket", "key"),
        Method::HEAD,
        uri,
        request_headers,
        input,
        objects,
        ScriptPolicy::default(),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );
    (request, objects, notifier)
}

fn stored() -> ObjectInfo {
    ObjectInfo {
        bucket: "bucket".into(),
        name: "key".into(),
        size: 10,
        mod_time: Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        e_tag: "1234".into(),
        content_type: "text/plain".into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn head_reports_the_length_and_range_without_opening_the_object() {
    let (request, objects, notifier) = request(headers(&[("range", "bytes=2-4")]), Some(stored()));

    let response = head_object(request).await.unwrap();

    assert_eq!(response.status, Some(StatusCode::PARTIAL_CONTENT));
    assert_eq!(response.output.content_length, Some(3));
    assert_eq!(response.output.content_range.as_deref(), Some("bytes 2-4/10"));
    assert_eq!(response.headers[http::header::ETAG], "\"1234\"");
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_ACCESSED_HEAD)]
    );
}

#[tokio::test]
async fn head_with_part_number_on_an_empty_object_has_no_multipart_count() {
    let empty = ObjectInfo { size: 0, ..stored() };
    let (request, objects, _) = request_to("/bucket/key?partNumber=1", HeaderMap::new(), Some(empty));

    let response = Adapter.head_object(request).await.unwrap();

    assert_eq!(response.output.content_length, Some(0));
    assert!(!response.headers.contains_key("x-amz-mp-parts-count"));
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
}

#[tokio::test]
async fn head_of_a_customer_encrypted_object_requires_the_customer_key() {
    use md5::{Digest, Md5};
    use s3lite_services::cmd::{AppState, ObjectInfoEncRange, SealRequest, new_encrypt_metadata_with};
    use s3lite_services::internal::crypto;

    let state = AppState::new();
    let mut object = stored();
    let key = new_encrypt_metadata_with(
        state.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC), key_id: "", key: &[17; 32],
            bucket: "bucket", object: "key", crypto_ctx: Default::default(),
        },
        &mut object.user_defined,
    ).await.unwrap();
    object.e_tag = hex::encode(key.seal_e_tag(&Md5::digest(b"0123456789")));
    object.size = object.encrypted_size();
    let (request, objects, notifier) = request(HeaderMap::new(), Some(object));

    let error = Adapter.head_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InvalidRequest);
    assert!(error.message().unwrap().contains("correct parameters"));
    assert_eq!(error.status_code(), Some(StatusCode::BAD_REQUEST));
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn anonymous_head_discloses_a_missing_key_only_when_the_caller_can_list() {
    use s3lite_services::pkg::policy;
    use s3lite_types::cmd::InsufficientReadQuorum;

    for (may_list, lost_quorum, expected, backend_reads) in [
        (false, false, S3ErrorCode::AccessDenied, 0),
        (true, false, S3ErrorCode::NoSuchKey, 1),
        (true, true, S3ErrorCode::AccessDenied, 1),
    ] {
        let actions = if may_list { vec![policy::LIST_BUCKET_ACTION] } else { vec![] };
        let (request, objects, _, notifier) = request_with_notifier(
            "HeadObject", ("bucket", "key"), Method::HEAD, "/bucket/key", HeaderMap::new(),
            HeadObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
            ScriptedObjects {
                object_info_error: parking_lot::Mutex::new(lost_quorum.then(|| InsufficientReadQuorum::default().into())),
                ..Default::default()
            },
            ScriptPolicy { only: Some(actions), ..Default::default() },
            ScriptMetadata::default(), ScriptNotifier::default(),
        );

        let error = Adapter.head_object(request).await.unwrap_err();

        assert_eq!(error.code(), &expected);
        assert_eq!(objects.asked(), vec!["get_object_info bucket key"; backend_reads]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn head_returns_invalid_range_when_the_start_is_past_the_end_of_the_object() {
    let (request, objects, notifier) = request(headers(&[("range", "bytes=10-")]), Some(stored()));

    let error = Adapter.head_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InvalidRange);
    assert_eq!(error.status_code(), Some(StatusCode::RANGE_NOT_SATISFIABLE));
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn head_rejects_a_malformed_version_before_looking_up_the_object() {
    use s3lite_types::reloc::api_errors::ERR_INVALID_VERSION_ID;

    let (mut request, objects, notifier) = request_to(
        "/bucket/key?versionId=not-a-version",
        HeaderMap::new(),
        Some(stored()),
    );
    request.input.version_id = Some("not-a-version".into());

    let error = Adapter.head_object(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_INVALID_VERSION_ID).code());
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn head_reports_not_modified_when_the_etag_matches() {
    let (request, objects, notifier) = request(headers(&[("if-none-match", "\"1234\"")]), Some(stored()));

    let error = head_object(request).await.unwrap_err();

    assert_eq!(error.status_code(), Some(StatusCode::NOT_MODIFIED));
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn head_returns_no_such_key_for_an_allowed_lookup_of_a_missing_object() {
    let (request, objects, notifier) = request(headers(&[]), None);

    let error = head_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchKey);
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_signed_head_reports_the_missing_key_or_bucket_without_an_access_event() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::s3_client::signer::SignRequest;
    use s3lite_types::cmd::BucketNotFound;
    use tower::ServiceExt as _;

    let (template, objects, notifier) = request(HeaderMap::new(), None);
    let state = Prepared::of(&template.extensions).state;
    let service = crate::stack::build(state, crate::front::service(state));
    let signed = || signed_peer_request(
        state,
        SignRequest {
            method: "HEAD".into(), host: "s3.example".into(), path: "/bucket/key".into(),
            query: Vec::new(), headers: Vec::new(),
        },
        bytes::Bytes::new(),
    );

    let missing_key = service.clone().oneshot(signed()).await.unwrap();
    *objects.object_info_error.lock() = Some(BucketNotFound {
        bucket: "bucket".into(), ..Default::default()
    }.into());
    let missing_bucket = service.oneshot(signed()).await.unwrap();

    assert_eq!(missing_key.status(), StatusCode::NOT_FOUND);
    assert_eq!(missing_bucket.status(), StatusCode::NOT_FOUND);
    assert_eq!(objects.asked(), ["get_object_info bucket key", "get_object_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn head_returns_a_requested_checksum_for_the_full_object() {
    let payload = b"0123456789";
    let mut checksum = hash::new_checksum_from_data(hash::CHECKSUM_SHA256, payload).unwrap();
    let object = ObjectInfo {
        checksum: checksum.append_to(Vec::new(), None),
        ..stored()
    };
    let (full, _, _) = request(headers(&[("x-amz-checksum-mode", "ENABLED")]), Some(object.clone()));
    let (range, _, _) = request(
        headers(&[("x-amz-checksum-mode", "ENABLED"), ("range", "bytes=2-4")]),
        Some(object),
    );

    let full = Adapter.head_object(full).await.unwrap();
    let range = Adapter.head_object(range).await.unwrap();

    assert_eq!(full.headers["x-amz-checksum-sha256"], checksum.encoded);
    assert_eq!(full.output.content_length, Some(payload.len() as i64));
    assert_eq!(range.output.content_length, Some(3));
    assert!(!range.headers.contains_key("x-amz-checksum-sha256"));
}

#[tokio::test]
async fn head_rejects_an_empty_suffix_and_a_range_with_a_part_number_before_lookup() {
    for (uri, range, code) in [
        ("/bucket/key", "bytes=-0", S3ErrorCode::InvalidRange),
        ("/bucket/key?partNumber=1", "bytes=2-4", S3ErrorCode::InvalidRequest),
    ] {
        let (request, objects, notifier) = request_to(uri, headers(&[("range", range)]), Some(stored()));

        let error = Adapter.head_object(request).await.unwrap_err();

        assert_eq!(error.code(), &code);
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn head_rejects_sse_s3_and_sse_kms_write_headers_before_storage() {
    for algorithm in ["AES256", "aws:kms"] {
        let (request, objects, notifier) = request(
            headers(&[("x-amz-server-side-encryption", algorithm)]), Some(stored()),
        );

        let error = Adapter.head_object(request).await.unwrap_err();

        assert_eq!(error.status_code(), Some(StatusCode::BAD_REQUEST));
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_bucket_listing_grant_distinguishes_a_missing_key_from_a_denied_existing_key() {
    for (object, code) in [(None, S3ErrorCode::NoSuchKey), (Some(stored()), S3ErrorCode::AccessDenied)] {
        let input = HeadObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() };
        let (request, objects, _, notifier) = request_with_notifier(
            "HeadObject", ("bucket", "key"), Method::HEAD, "/bucket/key", HeaderMap::new(), input,
            ScriptedObjects { object, ..Default::default() },
            ScriptPolicy { only: Some(vec![policy::LIST_BUCKET_ACTION]), ..Default::default() },
            ScriptMetadata::default(), ScriptNotifier::default(),
        );

        assert_eq!(Adapter.head_object(request).await.unwrap_err().code(), &code);
        assert_eq!(objects.asked(), ["get_object_info bucket key"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn head_for_a_multipart_part_reports_the_span_and_the_total_part_count() {
    use s3lite_types::cmd::ObjectPartInfo;
    let object = ObjectInfo {
        e_tag: "6178ea72b3ee0394a6aac058d2196226-2".into(),
        parts: vec![
            ObjectPartInfo { number: 1, size: 4, actual_size: 4, ..Default::default() },
            ObjectPartInfo { number: 2, size: 6, actual_size: 6, ..Default::default() },
        ],
        ..stored()
    };
    let (request, objects, _) = request_to("/bucket/key?partNumber=2", HeaderMap::new(), Some(object));

    let response = Adapter.head_object(request).await.unwrap();

    assert_eq!(response.status, Some(StatusCode::PARTIAL_CONTENT));
    assert_eq!(response.output.content_length, Some(6));
    assert_eq!(response.output.content_range.as_deref(), Some("bytes 4-9/10"));
    assert_eq!(response.headers["x-amz-mp-parts-count"], "2");
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
}

#[tokio::test]
async fn head_reports_when_a_requested_multipart_part_does_not_exist() {
    use s3lite_types::cmd::ObjectPartInfo;
    use s3lite_types::reloc::api_errors::ERR_INVALID_PART_NUMBER;

    let object = ObjectInfo {
        parts: vec![
            ObjectPartInfo { number: 1, size: 4, actual_size: 4, ..Default::default() },
            ObjectPartInfo { number: 2, size: 6, actual_size: 6, ..Default::default() },
        ],
        ..stored()
    };
    let (request, objects, notifier) = request_to("/bucket/key?partNumber=3", HeaderMap::new(), Some(object));

    let error = Adapter.head_object(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_INVALID_PART_NUMBER).code());
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn head_expiry_hides_an_expired_object_and_retains_the_head_of_an_expired_restore_copy() {
    use crate::ctx::Prepared;
    use s3lite_ctx::Ctx;
    use s3lite_services::cmd::new_bucket_target_sys;
    use s3lite_services::internal::bucket::lifecycle;

    const XML: &[u8] = b"<LifecycleConfiguration><Rule><ID>expire</ID><Status>Enabled</Status>\
        <Filter><Prefix>key</Prefix></Filter><Expiration><Days>2</Days></Expiration></Rule></LifecycleConfiguration>";
    let lifecycle = lifecycle::parse_lifecycle_config(XML).unwrap();
    let expired_at = stored().mod_time;
    let expired = ObjectInfo { is_latest: true, ..stored() };
    let fresh = ObjectInfo { is_latest: true, mod_time: Timestamp::now(), ..stored() };
    let mut restored = ObjectInfo { restore_expires: expired_at, ..fresh.clone() };
    restored.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    for (object, expired) in [(expired, true), (fresh, false), (restored, false)] {
        let input = HeadObjectInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() };
        let (request, objects, _, notifier) = request_with_notifier(
            "HeadObject", ("bucket", "key"), Method::HEAD, "/bucket/key", HeaderMap::new(), input,
            ScriptedObjects { object: Some(object), ..Default::default() }, ScriptPolicy::default(),
            ScriptMetadata {
                lifecycle: Some(lifecycle.clone()), object_lock_retention: Some(Default::default()),
                replication_missing: true, ..Default::default()
            },
            ScriptNotifier::default(),
        );
        let state = Prepared::of(&request.extensions).state;
        let background = Ctx::background().child();
        background.cancel();
        state.repl.bucket_target_sys.svc_set(Some(new_bucket_target_sys(background, state)));

        let response = Adapter.head_object(request).await;

        if expired {
            assert_eq!(response.unwrap_err().code(), &S3ErrorCode::NoSuchKey);
            assert!(notifier.calls.lock().is_empty());
        } else {
            assert_eq!(response.unwrap().output.content_length, Some(10));
            assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_ACCESSED_HEAD)]);
        }
        assert_eq!(objects.asked(), ["get_object_info bucket key"]);
    }
}

#[tokio::test]
async fn a_head_of_a_delete_marker_reports_its_version_and_replication_readiness() {
    use s3lite_types::cmd::{MethodNotAllowed, with_object_info};
    const VERSION: &str = "c58f7ee6-c888-456a-b8fb-4869f402f985";
    let uri = format!("/bucket/key?versionId={VERSION}");
    for latest_exists in [true, false] {
        let marker = ObjectInfo { version_id: VERSION.into(), delete_marker: true, ..stored() };
        let failure = with_object_info(marker, MethodNotAllowed { bucket: "bucket".into(), object: "key".into(), ..Default::default() }.into());
        let input = HeadObjectInput { bucket: "bucket".into(), key: "key".into(), version_id: Some(VERSION.into()), ..Default::default() };
        let (request, objects, _, notifier) = request_with_notifier(
            "HeadObject", ("bucket", "key"), Method::HEAD, &uri, headers(&[("x-s3lite-check-replication-ready", "true")]), input,
            ScriptedObjects { object_info_error: parking_lot::Mutex::new(Some(failure)), object: latest_exists.then(stored), ..Default::default() },
            ScriptPolicy::default(), ScriptMetadata::default(), ScriptNotifier::default(),
        );

        let error = Adapter.head_object(request).await.unwrap_err();

        assert_eq!(error.code(), &S3ErrorCode::MethodNotAllowed);
        let headers = error.headers().unwrap();
        assert_eq!(headers["x-amz-delete-marker"], "true");
        assert_eq!(headers["x-amz-version-id"], VERSION);
        assert_eq!(headers.get("x-s3lite-replication-ready").and_then(|value| value.to_str().ok()), latest_exists.then_some("true"));
        assert_eq!(objects.asked(), ["get_object_info bucket key", "get_object_info bucket key"]);
        assert_eq!(*objects.object_info_versions.lock(), [VERSION, ""]);
        assert!(notifier.calls.lock().is_empty());
    }
}
