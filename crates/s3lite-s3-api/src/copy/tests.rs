use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, StoredObject, headers, request_with_notifier,
};
use crate::{front, stack};
use axum::body::Body;
use http::{Method, StatusCode};
use md5::{Digest, Md5};
use s3lite_services::cmd::{AppState, decrypt_object_meta_with, new_bucket_sse_config_sys, new_tier_config_mgr};
use s3lite_services::internal::bucket::versioning::Versioning;
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, event, hash, http as xhttp, kms};
use s3lite_services::pkg::policy;
use s3lite_services::sio;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ObjectInfo, PartInfo};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Arc;
use tower::ServiceExt;

const DATA: &[u8] = b"archived record";
const VERSION: &str = "2bcbecb7-b4ca-4df3-adbf-a268db2311b8";

fn fixture(source: &str, destination: &str) -> (stack::Stack, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let (state, objects, notifier) = copy_state(source, destination, DATA);
    (stack::build(state, front::service(state)), objects, notifier)
}

fn copy_state(
    source: &str,
    destination: &str,
    data: &[u8],
) -> (&'static AppState, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    copy_state_with_source(source, destination, data, |_| {})
}

fn copy_state_with_source(
    source: &str,
    destination: &str,
    data: &[u8],
    configure: impl FnOnce(&mut ObjectInfo),
) -> (&'static AppState, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let same_key = source == destination;
    let checksum = if same_key {
        hash::new_checksum_from_data(hash::CHECKSUM_SHA256, data)
            .unwrap()
            .append_to(Vec::new(), None)
    } else {
        Vec::new()
    };
    let mut info = ObjectInfo {
        bucket: "records".into(),
        name: source.into(),
        size: data.len() as i64,
        e_tag: hex::encode(Md5::digest(data)),
        mod_time: Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        user_tags: "region=west".into(),
        user_defined: HashMap::from([("x-amz-meta-original".into(), "archive".into())]),
        checksum,
        ..Default::default()
    };
    configure(&mut info);
    let objects = ScriptedObjects {
        stored_object: Some(StoredObject {
            info: info.clone(),
            data: data.to_vec(),
        }),
        written: ObjectInfo {
            name: destination.into(),
            version_id: if same_key { String::new() } else { VERSION.into() },
            ..info
        },
        part: PartInfo {
            e_tag: hex::encode(Md5::digest(&data[2..7])),
            ..Default::default()
        },
        ..Default::default()
    };
    let (setup, objects, _, notifier) = request_with_notifier(
        "CopyObject",
        ("records", destination),
        Method::PUT,
        "/records/archive",
        headers(&[]),
        (),
        objects,
        ScriptPolicy::default(),
        ScriptMetadata {
            versioning: (!same_key).then(|| Versioning {
                status: "Enabled".into(),
                ..Default::default()
            }),
            object_lock_retention: Some(Default::default()),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&setup.extensions).state;
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    *state.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*encryption));
    *state.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports())));
    (state, objects, notifier)
}

#[tokio::test]
async fn copying_between_keys_streams_the_source_bytes_and_preserves_metadata() {
    let (stack, objects, notifier) = fixture("source", "archive");
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .body(Body::empty())
        .unwrap();

    let (head, body) = stack.oneshot(request).await.unwrap().into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();

    assert_eq!(
        head.status,
        StatusCode::OK,
        "{}; {:?}",
        String::from_utf8_lossy(&body),
        objects.asked()
    );
    assert_eq!(head.headers["x-amz-version-id"], VERSION);
    assert_eq!(
        objects.asked(),
        [
            "lock_objects 2",
            "get_object_n_info records source",
            "prepare_copy_object",
            "copy_object"
        ]
    );
    let writes = objects.copy_writes.lock();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].bytes, DATA);
    assert!(!writes[0].metadata_only);
    assert_eq!(writes[0].metadata["x-amz-meta-original"], "archive");
    assert_eq!(writes[0].metadata[xhttp::AMZ_OBJECT_TAGGING], "region=west");
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_COPY)]
    );
}

#[tokio::test]
async fn copying_a_legacy_source_name_with_a_literal_percent_reads_the_named_key() {
    let (service, objects, _) = fixture("report%", "archive");
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/report%")
        .body(Body::empty())
        .unwrap();

    let response = service.oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();

    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert!(objects.asked().iter().any(|call| call == "get_object_n_info records report%"));
    assert_eq!(objects.copy_writes.lock()[0].bytes, DATA);
}

#[tokio::test]
async fn copying_a_null_source_version_reports_its_identity_and_the_destination_expiration() {
    use s3lite_services::internal::bucket::lifecycle::Lifecycle;

    const XML: &[u8] = br#"<LifecycleConfiguration><Rule><ID>archive-retention</ID><Status>Enabled</Status>
        <Filter><Prefix>archive</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#;
    let (state, objects, _) = copy_state_with_source("source", "archive", DATA, |info| {
        info.version_id = "null".into();
        info.is_latest = true;
    });
    state.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(ScriptMetadata {
        lifecycle: Some(Lifecycle::unmarshal_xml_bytes(XML).unwrap()),
        ..Default::default()
    })));
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source?versionId=null")
        .body(Body::empty())
        .unwrap();

    let (head, body) = stack::build(state, front::service(state)).oneshot(request).await.unwrap().into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();

    assert_eq!(head.status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(head.headers["x-amz-copy-source-version-id"], "null");
    assert_eq!(head.headers["x-amz-version-id"], VERSION);
    let expiry = head.headers["x-amz-expiration"].to_str().unwrap();
    assert!(expiry.contains("rule-id=\"archive-retention\""), "{expiry}");
    assert_eq!(objects.copy_writes.lock()[0].bytes, DATA);
}

#[tokio::test]
async fn copying_reports_a_source_quorum_failure_after_checking_the_metadata() {
    use s3lite_types::cmd::InsufficientReadQuorum;
    use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_READ;

    let (stack, objects, notifier) = fixture("source", "archive");
    *objects.open_after_info_error.lock() = Some(InsufficientReadQuorum {
        bucket: "records".into(), object: "source".into(), ..Default::default()
    }.into());
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let code = crate::errors::from_code(ERR_SLOW_DOWN_READ);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains(&format!("<Code>{}</Code>", code.code().as_str())));
    assert_eq!(objects.asked(), ["lock_objects 2", "get_object_n_info records source"]);
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert!(objects.copy_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_failed_copy_plan_releases_the_reader_and_the_namespace_locks() {
    let (stack, objects, notifier) = fixture("source", "archive");
    *objects.copy_plan.lock() = Some(Err(anyhow::anyhow!("destination pool unavailable")));
    let request = http::Request::put("/records/archive")
        .header("host", "s3.example")
        .header("x-amz-copy-source", "/records/source")
        .body(Body::empty())
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        objects.asked(),
        [
            "lock_objects 2",
            "get_object_n_info records source",
            "prepare_copy_object"
        ]
    );
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    tokio::time::timeout(std::time::Duration::from_secs(1), objects.read_closed.notified())
        .await
        .expect("the read must close after the copy plan fails");
    assert!(objects.copy_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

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

async fn assert_source_tags_deny_copy(skip_precondition: bool) {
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
