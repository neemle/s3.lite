use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copying_a_compressible_object_records_the_original_length_with_the_compressed_bytes() {
    use s3lite_services::cmd::new_get_object_reader;
    use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};
    use tokio::io::AsyncReadExt as _;

    let data = b"archived records\n".repeat(1024);
    for encrypted in [false, true] {
        let (state, objects, _) = copy_state("source", "archive", &data);
        state.cells.cfg.compress_config.write().enabled = true;
        let mut request = http::Request::put("/records/archive")
            .header("host", "s3.example")
            .header("x-amz-copy-source", "/records/source")
            .header("content-type", "text/plain");
        if encrypted {
            state.cells.cfg.compress_config.write().allow_encrypted = true;
            *state.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("archive-key", &[7; 32]).unwrap()));
            request = request.header(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256");
        }

        let stack = stack::build(state, front::service(state));
        let (head, body) = stack.oneshot(request.body(Body::empty()).unwrap()).await.unwrap().into_parts();
        let body = axum::body::to_bytes(body, 4096).await.unwrap();
        assert_eq!(head.status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        assert_eq!(head.headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION), encrypted);
        let (bytes, metadata) = {
            let writes = objects.copy_writes.lock();
            let [write] = writes.as_slice() else { panic!("expected one stored copy") };
            assert!(!write.bytes.is_empty());
            assert!(write.bytes.len() < data.len());
            assert_eq!(write.metadata[&format!("{RESERVED_METADATA_PREFIX}compression")], COMPRESSION_ALGORITHM_V2);
            assert_eq!(write.metadata[&format!("{RESERVED_METADATA_PREFIX}actual-size")], data.len().to_string());
            assert_eq!(crypto::S3.is_encrypted(&write.metadata), encrypted);
            assert!(write.options.index_cb.is_some());
            (write.bytes.clone(), write.metadata.clone())
        };
        let info = ObjectInfo {
            bucket: "records".into(), name: "archive".into(), size: bytes.len() as i64, user_defined: metadata,
            ..Default::default()
        };
        let headers = http::HeaderMap::new();
        let (mut open, offset, length) = new_get_object_reader(state.host_ports(), None, info, &Default::default(), &headers).await.unwrap();
        assert_eq!((offset, length), (0, bytes.len() as i64));
        let mut reader = open(Box::new(Cursor::new(bytes)), &headers, Vec::new()).await.unwrap();
        let mut restored = Vec::new();
        reader.read_to_end(&mut restored).await.unwrap();
        assert_eq!(restored, data);
    }
}

#[tokio::test]
async fn invalid_copy_directives_and_storage_classes_are_refused_before_storage() {
    for (name, value, code) in [
        (
            xhttp::AMZ_METADATA_DIRECTIVE,
            "MERGE",
            s3lite_types::reloc::api_errors::ERR_INVALID_METADATA_DIRECTIVE,
        ),
        (
            xhttp::AMZ_TAG_DIRECTIVE,
            "MERGE",
            s3lite_types::reloc::api_errors::ERR_INVALID_TAG_DIRECTIVE,
        ),
        (
            xhttp::AMZ_STORAGE_CLASS,
            "INVALID_CLASS",
            s3lite_types::reloc::api_errors::ERR_INVALID_STORAGE_CLASS,
        ),
    ] {
        let (stack, objects, notifier) = fixture("source", "archive");
        let request = http::Request::put("/records/archive")
            .header("host", "s3.example")
            .header("x-amz-copy-source", "/records/source")
            .header(name, value)
            .body(Body::empty())
            .unwrap();

        let response = stack.oneshot(request).await.unwrap();

        let expected = crate::errors::from_code(code);
        assert_eq!(Some(response.status()), expected.status_code());
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains(expected.message().unwrap()));
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn an_invalid_source_version_is_refused_before_taking_the_copy_locks() {
    let (stack, objects, notifier) = fixture("source", "archive");
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source?versionId=archived")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>NoSuchVersion</Code>"));
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_caller_that_can_write_the_destination_but_cannot_read_the_source_cannot_begin_the_copy() {
    let (state, objects, notifier) = copy_state("source", "archive", DATA);
    state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        only: Some(vec![policy::PUT_OBJECT_ACTION]),
        ..Default::default()
    })));
    let stack = stack::build(state, front::service(state));
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_caller_without_permission_to_write_the_destination_cannot_begin_a_copy() {
    let (state, objects, notifier) = copy_state("source", "archive", DATA);
    state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        only: Some(vec![policy::GET_OBJECT_ACTION]),
        ..Default::default()
    })));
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
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn copy_checks_the_stored_source_tags_before_writing_the_destination() {
    assert_source_tags_deny_copy(false).await;
}

#[tokio::test]
async fn copy_checks_source_tags_when_the_reader_skips_the_precondition_callback() {
    assert_source_tags_deny_copy(true).await;
}
