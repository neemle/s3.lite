use super::*;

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
