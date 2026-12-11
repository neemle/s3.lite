use super::*;

pub(super) async fn assert_source_tags_deny_copy(skip_precondition: bool) {
    use s3lite_services::cmd::new_policy_sys_over;

    let document = br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:PutObject"],"Resource":["arn:aws:s3:::records/archive"]},
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::records/source"],
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"shareable"}}}]}"#;
    let policy = policy::parse_bucket_policy_config(document.as_slice(), "records").unwrap();
    let (state, objects, notifier) = copy_state_with_source("source", "archive", DATA, |source| {
        source.user_tags = "classification=internal".into();
    });
    objects.skip_read_precondition.store(skip_precondition, std::sync::atomic::Ordering::Relaxed);
    state.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(ScriptMetadata {
        policy: Some(policy),
        ..Default::default()
    })));
    state
        .buckets
        .policy_sys
        .svc_set(Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys))));
    let stack = stack::build(state, front::service(state));
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header(xhttp::AMZ_COPY_SOURCE, "/records/source")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>AccessDenied</Code>"));
    assert_eq!(objects.asked(), ["lock_objects 2", "get_object_n_info records source"]);
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert!(objects.copy_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
    if skip_precondition {
        tokio::time::timeout(std::time::Duration::from_secs(5), objects.read_closed.notified()).await.unwrap();
    }
}

#[tokio::test]
async fn when_the_source_disappears_or_its_etag_changes_copy_releases_both_locks() {
    for (source, if_match, status, code) in [
        ("missing", None, StatusCode::NOT_FOUND, "NoSuchKey"),
        (
            "source",
            Some("\"another-version\""),
            StatusCode::PRECONDITION_FAILED,
            "PreconditionFailed",
        ),
    ] {
        let (stack, objects, notifier) = fixture("source", "archive");
        let source_header = format!("/records/{source}");
        let mut request = http::Request::put("/records/archive")
            .header("host", "s3.example")
            .header("x-amz-copy-source", source_header);
        if let Some(etag) = if_match {
            request = request.header("x-amz-copy-source-if-match", etag);
        }

        let response = stack.oneshot(request.body(Body::empty()).unwrap()).await.unwrap();

        assert_eq!(response.status(), status);
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains(&format!("<Code>{code}</Code>")));
        assert_eq!(
            objects.asked(),
            [
                "lock_objects 2".to_string(),
                format!("get_object_n_info records {source}")
            ]
        );
        assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_copy_sets_the_requested_storage_class_and_keeps_the_sources_user_metadata() {
    let (stack, objects, _) = fixture("source", "archive");
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .header("x-amz-storage-class", "REDUCED_REDUNDANCY")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let writes = objects.copy_writes.lock();
    assert_eq!(writes[0].metadata[xhttp::AMZ_STORAGE_CLASS], "REDUCED_REDUNDANCY");
    assert_eq!(writes[0].metadata["x-amz-meta-original"], "archive");
    assert_eq!(writes[0].bytes, DATA);
}

#[tokio::test]
async fn copying_preserves_a_full_source_checksum_unless_the_request_selects_another_algorithm() {
    for requested_checksum in [None, Some("SHA256")] {
        let mut expected = hash::new_checksum_from_data(hash::CHECKSUM_CRC32, DATA).unwrap();
        let (state, objects, _) = copy_state_with_source("source", "archive", DATA, |source| {
            source.checksum = expected.append_to(Vec::new(), None);
        });
        let stack = stack::build(state, front::service(state));
        let mut request = http::Request::put("/records/archive")
            .header("host", "s3.example")
            .header("x-amz-copy-source", "/records/source");
        if let Some(algorithm) = requested_checksum {
            request = request.header("x-amz-checksum-algorithm", algorithm);
        }

        let response = stack.oneshot(request.body(Body::empty()).unwrap()).await.unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let writes = objects.copy_writes.lock();
        let write = &writes[0];
        assert_eq!(write.bytes, DATA);
        if requested_checksum.is_some() {
            assert_eq!(write.options.want_server_side_checksum_type, hash::CHECKSUM_SHA256);
            assert!(write.options.want_checksum.is_none());
        } else {
            let saved = write.options.want_checksum.as_ref().unwrap();
            assert_eq!(saved.type_, hash::CHECKSUM_CRC32);
            assert_eq!(saved.raw, expected.raw);
            assert!(!write.options.want_server_side_checksum_type.is_set());
        }
    }
}

#[tokio::test]
async fn copying_a_multipart_object_recomputes_its_composite_checksum_over_the_whole_content() {
    use s3lite_types::cmd::ObjectPartInfo;

    const MIN_PART: usize = 5 << 20;
    let mut data = vec![b'a'; MIN_PART];
    data.extend_from_slice(DATA);
    let (state, objects, _) = copy_state_with_source("source", "archive", &data, |source| {
        let (first, second) = data.split_at(MIN_PART);
        let algorithm = hash::CHECKSUM_SHA256;
        let part_digests = [
            hash::new_checksum_from_data(algorithm, first).unwrap().raw,
            hash::new_checksum_from_data(algorithm, second).unwrap().raw,
        ]
        .concat();
        let composite = algorithm | hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART;
        source.checksum = hash::new_checksum_from_data(composite, &part_digests)
            .unwrap()
            .append_to(Vec::new(), Some(&part_digests));
        source.parts = [first, second]
            .into_iter()
            .enumerate()
            .map(|(position, data)| ObjectPartInfo {
                number: position + 1,
                size: data.len() as i64,
                actual_size: data.len() as i64,
                ..Default::default()
            })
            .collect();
    });
    let stack = stack::build(state, front::service(state));
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let writes = objects.copy_writes.lock();
    assert_eq!(writes[0].bytes, data);
    assert!(writes[0].options.want_checksum.is_none());
    assert_eq!(writes[0].options.want_server_side_checksum_type, hash::CHECKSUM_SHA256);
}
