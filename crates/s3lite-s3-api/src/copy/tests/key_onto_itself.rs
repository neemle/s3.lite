use super::*;

#[tokio::test]
async fn copying_a_key_onto_itself_requires_a_change_and_can_replace_only_metadata() {
    for replacement in [false, true] {
        let (stack, objects, notifier) = fixture("archive", "archive");
        let mut request = http::Request::put("/records/archive")
            .header("host", "s3.example")
            .header("x-amz-copy-source", "/records/archive");
        if replacement {
            request = request
                .header("x-amz-metadata-directive", "REPLACE")
                .header("x-amz-meta-revised", "current");
        }

        let response = stack.oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();

        let writes = objects.copy_writes.lock();
        if replacement {
            assert_eq!(
                status,
                StatusCode::OK,
                "{}; {:?}",
                String::from_utf8_lossy(&body),
                objects.asked()
            );
            assert_eq!(writes.len(), 1);
            assert!(writes[0].metadata_only);
            assert!(writes[0].bytes.is_empty());
            assert_eq!(writes[0].metadata["X-Amz-Meta-Revised"], "current");
            assert!(!writes[0].metadata.contains_key("x-amz-meta-original"));
        } else {
            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "{}; {:?}",
                String::from_utf8_lossy(&body),
                objects.asked()
            );
            assert!(writes.is_empty());
            assert!(notifier.calls.lock().is_empty());
        }
        assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    }
}

#[tokio::test]
async fn replacing_metadata_on_a_legacy_key_rewrites_its_data() {
    let (state, objects, _) = copy_state_with_source("archive", "archive", DATA, |source| {
        source.legacy = true;
    });
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/archive")
        .header("x-amz-metadata-directive", "REPLACE")
        .header("x-amz-meta-category", "reprocessed")
        .body(Body::empty())
        .unwrap();

    let response = stack::build(state, front::service(state)).oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let writes = objects.copy_writes.lock();
    assert_eq!(writes.len(), 1);
    assert!(!writes[0].metadata_only);
    assert_eq!(writes[0].bytes, DATA);
    assert_eq!(writes[0].metadata["X-Amz-Meta-Category"], "reprocessed");
    assert!(!writes[0].metadata.contains_key("x-amz-meta-original"));
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
}

#[tokio::test]
async fn replacing_metadata_keeps_the_compression_entries_of_the_existing_data() {
    use s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2;
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;

    let compression = format!("{RESERVED_METADATA_PREFIX}compression");
    let actual = format!("{RESERVED_METADATA_PREFIX}actual-size");
    let data = vec![b'a'; 32 * 1024];
    let (state, objects, _) = copy_state_with_source("archive", "archive", &data, |info| {
        info.size = 2048;
        info.user_defined.insert(compression.clone(), COMPRESSION_ALGORITHM_V2.into());
        info.user_defined.insert(actual.clone(), data.len().to_string());
    });
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/archive")
        .header("x-amz-metadata-directive", "REPLACE")
        .header("x-amz-meta-category", "backup")
        .body(Body::empty())
        .unwrap();

    let response = stack::build(state, front::service(state)).oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let writes = objects.copy_writes.lock();
    let [write] = writes.as_slice() else { panic!("expected one metadata update") };
    assert!(write.metadata_only);
    assert!(write.bytes.is_empty());
    assert_eq!(write.metadata[&compression], COMPRESSION_ALGORITHM_V2);
    assert_eq!(write.metadata[&actual], data.len().to_string());
    assert_eq!(write.metadata["X-Amz-Meta-Category"], "backup");
}

#[tokio::test]
async fn copying_with_duplicate_replacement_tags_does_not_write_the_destination() {
    let (stack, objects, notifier) = fixture("source", "archive");
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .header("x-amz-tagging-directive", "REPLACE")
        .header("x-amz-tagging", "area=west&area=east")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let document = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let text = String::from_utf8_lossy(&document);
    assert!(text.contains("<Code>InvalidTag</Code>"), "{text}");
    assert!(objects.copy_writes.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn copying_a_part_passes_the_requested_inclusive_range_and_its_bytes_to_storage() {
    let (stack, objects, _) = fixture("source", "archive");
    let request = http::Request::put("/records/archive?partNumber=4&uploadId=upload-1")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .header("x-amz-copy-source-range", "bytes=2-6")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let xml = String::from_utf8_lossy(&body);

    assert_eq!(status, StatusCode::OK, "{xml}; {:?}", objects.asked());
    let expected_etag = hex::encode(Md5::digest(&DATA[2..7]));
    assert!(xml.contains(&expected_etag), "{xml}");
    let writes = objects.copied_parts.lock();
    assert_eq!(writes.len(), 1);
    let (start, length, write) = &writes[0];
    assert_eq!((*start, *length), (2, 5));
    assert_eq!(write.bytes, &DATA[2..7]);
    assert_eq!(write.etag, expected_etag);
    assert_eq!(
        objects.asked(),
        [
            "get_object_n_info records source",
            "get_multipart_info upload-1",
            "copy_object_part"
        ]
    );
}

#[tokio::test]
async fn a_copy_part_rejects_direct_kms_settings_and_untrusted_replica_status_before_storage() {
    for (name, value, status, code) in [
        (
            xhttp::AMZ_SERVER_SIDE_ENCRYPTION,
            "aws:kms",
            StatusCode::NOT_IMPLEMENTED,
            "NotImplemented",
        ),
        (
            xhttp::AMZ_BUCKET_REPLICATION_STATUS,
            "REPLICA",
            StatusCode::FORBIDDEN,
            "AccessDenied",
        ),
    ] {
        let (stack, objects, notifier) = fixture("source", "archive");
        let request = http::Request::put("/records/archive?uploadId=upload-1&partNumber=1")
            .header("host", "s3.example")
            .header(xhttp::AMZ_COPY_SOURCE, "/records/source")
            .header(name, value)
            .body(Body::empty())
            .unwrap();

        let response = stack.oneshot(request).await.unwrap();

        assert_eq!(response.status(), status);
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains(&format!("<Code>{code}</Code>")));
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn a_copy_can_replace_the_tags_and_encrypt_the_destination_bytes() {
    let (state, objects, _) = copy_state("source", "archive", DATA);
    *state.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("archive-key", &[7; 32]).unwrap()));
    let stack = stack::build(state, front::service(state));
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .header("x-amz-tagging-directive", "REPLACE")
        .header("x-amz-tagging", "region=east")
        .header("x-amz-server-side-encryption", "AES256")
        .body(Body::empty())
        .unwrap();

    let (head, body) = stack.oneshot(request).await.unwrap().into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();
    assert_eq!(head.status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(head.headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], "AES256");
    let (encrypted, metadata) = {
        let writes = objects.copy_writes.lock();
        assert_eq!(writes.len(), 1);
        assert!(!writes[0].metadata_only);
        (writes[0].bytes.clone(), writes[0].metadata.clone())
    };
    assert_ne!(encrypted, DATA);
    assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], "region=east");
    assert_eq!(metadata["x-amz-meta-original"], "archive");
    assert!(crypto::S3.is_encrypted(&metadata));
    let key = decrypt_object_meta_with(state.host_ports(), &[], "records", "archive", &metadata)
        .await
        .unwrap();
    let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(
        Cursor::new(encrypted),
        sio::Config {
            key,
            ..Default::default()
        },
    )
    .unwrap();
    let mut plain = Vec::new();
    reader.read_to_end(&mut plain).unwrap();
    assert_eq!(plain, DATA);
}
