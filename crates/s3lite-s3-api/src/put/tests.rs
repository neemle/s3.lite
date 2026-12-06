use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::Method;
use md5::{Digest, Md5};
use s3lite_services::cmd::{decrypt_object_meta_with, new_bucket_sse_config_sys, new_tier_config_mgr};
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, event, kms};
use s3lite_services::sio;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    ERR_ENTITY_TOO_LARGE, ERR_INVALID_CHECKSUM, ERR_INVALID_DIGEST, ERR_INVALID_STORAGE_CLASS,
    ERR_MISSING_CONTENT_LENGTH, ERR_NOT_IMPLEMENTED,
};
use s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3s::dto::{PutObjectInput, StreamingBlob};
use s3s::{S3, S3Request};
use std::io::{Cursor, Read};
use std::sync::Arc;

fn request(
    bytes: Bytes,
    promised: &[u8],
    compression_enabled: bool,
    extra_headers: &[(&str, &str)],
) -> (S3Request<PutObjectInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    request_with_storage(bytes, promised, compression_enabled, extra_headers, |_| {})
}

fn request_with_storage(
    bytes: Bytes,
    promised: &[u8],
    compression_enabled: bool,
    extra_headers: &[(&str, &str)],
    configure: impl FnOnce(&mut ScriptedObjects),
) -> (S3Request<PutObjectInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let input = PutObjectInput {
        bucket: "records".into(),
        key: "archive".into(),
        content_length: Some(bytes.len() as i64),
        body: Some(StreamingBlob::from_bytes(bytes.clone())),
        ..Default::default()
    };
    let digest = Md5::digest(promised);
    let mut head = headers(&[
        ("content-length", &bytes.len().to_string()),
        ("content-md5", &STANDARD.encode(digest)),
        ("content-type", "text/plain"),
        ("x-amz-meta-category", "archive"),
    ]);
    head.extend(headers(extra_headers));
    let mut script = ScriptedObjects {
        written: ObjectInfo {
            bucket: "records".into(),
            name: "archive".into(),
            e_tag: hex::encode(digest),
            ..Default::default()
        },
        ..Default::default()
    };
    configure(&mut script);
    let (request, objects, _, notifier) = request_with_notifier(
        "PutObject",
        ("records", "archive"),
        Method::PUT,
        "/records/archive",
        head,
        input,
        script,
        ScriptPolicy::default(),
        ScriptMetadata {
            object_lock_retention: Some(Default::default()),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    state.cells.cfg.compress_config.write().enabled = compression_enabled;
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    *state.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*encryption));
    *state.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports())));
    (request, objects, notifier)
}

#[tokio::test]
async fn a_signed_put_without_replication_trust_cannot_choose_a_version_id() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    let payload = Bytes::from_static(b"updated record");
    let (template, objects, notifier) = request(payload.clone(), &payload, false, &[]);
    let state = Prepared::of(&template.extensions).state;
    let signed = signed_peer_request(
        state,
        SignRequest {
            method: "PUT".into(), host: "s3.example".into(), path: "/records/archive".into(),
            query: vec![("versionId".into(), "0194c86a-ce51-7a0c-80a8-b2bb6cafb951".into())],
            headers: Vec::new(),
        },
        payload,
    );

    let response = crate::stack::build(state, crate::front::service(state)).oneshot(signed).await.unwrap();

    assert_eq!(response.status(), http::StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>AccessDenied</Code>"));
    assert!(objects.put_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn conditional_put_uses_the_current_object_and_sends_the_failed_condition_headers() {
    let payload = Bytes::from_static(b"updated record");
    let stored = ObjectInfo {
        e_tag: "874f6c8acbeae8819b9fa6bb2ff814fc".into(),
        mod_time: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        ..Default::default()
    };
    let (refused, accepted) = (("if-none-match", "*"), ("if-match", stored.e_tag.as_str()));
    for condition in [refused, accepted] {
        let (request, objects, notifier) =
            request_with_storage(payload.clone(), &payload, false, &[condition], |objects| {
                objects.object = Some(stored.clone());
            });
        let result = Adapter.put_object(request).await;
        if condition == refused {
            let error = result.unwrap_err();
            assert_eq!(error.code(), &s3s::S3ErrorCode::PreconditionFailed);
            let headers = error.headers().unwrap();
            assert_eq!(headers["etag"].to_str().unwrap(), format!("\"{}\"", stored.e_tag));
            assert_eq!(
                headers["last-modified"].to_str().unwrap(),
                stored.mod_time.to_http_date()
            );
            assert!(objects.put_writes.lock().is_empty());
            assert!(notifier.calls.lock().is_empty());
        } else {
            result.unwrap();
            assert_eq!(objects.put_writes.lock()[0].bytes, payload.as_ref());
        }
    }
}

#[tokio::test]
async fn if_match_cannot_create_an_object_when_the_current_version_is_a_delete_marker() {
    let payload = Bytes::from_static(b"updated record");
    let (request, objects, notifier) =
        request_with_storage(payload.clone(), &payload, false, &[("if-match", "*")], |objects| {
            objects.object = Some(ObjectInfo {
                delete_marker: true,
                ..Default::default()
            });
        });

    let error = Adapter.put_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::NoSuchKey);
    assert!(objects.put_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn replacing_an_archived_object_queues_cleanup_after_a_successful_put() {
    use crate::doubles_tests::archive_cleanup_queue;
    use s3lite_services::cmd::Jentry;
    use s3lite_services::internal::bucket::lifecycle;

    let payload = Bytes::from_static(b"current report");
    let (request, objects, notifier) = request_with_storage(payload.clone(), &payload, false, &[], |objects| {
        let mut previous = ObjectInfo {
            bucket: "records".into(),
            name: "archive".into(),
            ..Default::default()
        };
        previous.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
        previous.transitioned_object.tier = "COLD".into();
        previous.transitioned_object.name = "previous-report".into();
        previous.transitioned_object.version_id = "archive-revision".into();
        objects.object = Some(previous);
    });
    let state = Prepared::of(&request.extensions).state;
    let mut cleanup = archive_cleanup_queue(state, objects.clone());

    let response = Adapter.put_object(request).await.unwrap();

    assert_eq!(
        response.output.e_tag.unwrap().value(),
        hex::encode(Md5::digest(&payload))
    );
    assert_eq!(objects.put_writes.lock()[0].bytes, payload.as_ref());
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_PUT)]
    );
    let job = tokio::time::timeout(std::time::Duration::from_secs(5), cleanup.recv())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let archived = job.as_any().downcast_ref::<Jentry>().unwrap();
    assert_eq!(
        (archived.bucket.as_str(), archived.object.as_str()),
        ("records", "archive")
    );
    assert_eq!(archived.remote_object, "previous-report");
    assert_eq!(archived.remote_version_id, "archive-revision");
    assert_eq!(archived.tier_name, "COLD");
}

#[tokio::test]
async fn put_checks_the_declared_sha256_before_committing_the_payload() {
    use s3lite_services::internal::hash::sha256::sum256;

    let payload = Bytes::from_static(b"current report");
    for (hashed, valid) in [(payload.as_ref(), true), (b"previous report".as_slice(), false)] {
        let sha256 = hex::encode(sum256(hashed));
        let (request, objects, notifier) =
            request(payload.clone(), &payload, false, &[("x-amz-content-sha256", &sha256)]);

        let result = Adapter.put_object(request).await;

        if valid {
            result.unwrap();
            assert_eq!(objects.put_writes.lock()[0].bytes, payload.as_ref());
        } else {
            let error = result.unwrap_err();
            assert_eq!(error.code().as_str(), "XAmzContentSHA256Mismatch");
            assert!(objects.put_writes.lock().is_empty());
            assert!(notifier.calls.lock().is_empty());
        }
    }
}

#[tokio::test]
async fn strict_uploads_reject_an_empty_payload_digest_on_a_nonempty_body() {
    use s3lite_services::internal::hash::sha256::sum256;

    let payload = Bytes::from_static(b"record exported by an older client");
    let empty_digest = hex::encode(sum256(b""));
    for strict in [false, true] {
        let (request, objects, notifier) = request(
            payload.clone(), &payload, false, &[("x-amz-content-sha256", &empty_digest)],
        );
        let state = Prepared::of(&request.extensions).state;
        state.cells.rt.server_ctxt.write().strict_s3_compat = strict;

        let result = Adapter.put_object(request).await;

        if strict {
            assert_eq!(result.unwrap_err().code().as_str(), "XAmzContentSHA256Mismatch");
            assert!(objects.put_writes.lock().is_empty());
            assert!(notifier.calls.lock().is_empty());
        } else {
            result.unwrap();
            assert_eq!(objects.put_writes.lock()[0].bytes, payload.as_ref());
        }
    }
}

#[tokio::test]
async fn an_empty_put_accepts_the_empty_payload_digest_in_strict_mode() {
    let empty_digest = hex::encode(s3lite_services::internal::hash::sha256::sum256(b""));
    let (request, objects, _) = request(Bytes::new(), b"", false, &[("x-amz-content-sha256", &empty_digest)]);
    Prepared::of(&request.extensions).state.cells.rt.server_ctxt.write().strict_s3_compat = true;

    let response = Adapter.put_object(request).await.unwrap();

    assert_eq!(response.output.e_tag.unwrap().value(), hex::encode(Md5::digest(b"")));
    assert!(objects.put_writes.lock()[0].bytes.is_empty());
}

#[tokio::test]
async fn a_put_of_a_new_key_in_a_bucket_with_a_tier_omits_the_null_version_and_cleanup() {
    use crate::doubles_tests::archive_cleanup_queue;
    use s3lite_services::internal::bucket::versioning::Versioning;
    use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

    let payload = Bytes::from_static(b"new report");
    let (request, objects, _) = request_with_storage(payload.clone(), &payload, false, &[], |objects| {
        objects.written.version_id = NULL_VERSION_ID.into();
    });
    let state = Prepared::of(&request.extensions).state;
    state.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(ScriptMetadata {
        versioning: Some(Versioning { status: "Suspended".into(), ..Default::default() }),
        ..Default::default()
    })));
    let mut cleanup = archive_cleanup_queue(state, objects.clone());

    let response = Adapter.put_object(request).await.unwrap();

    assert!(!response.headers.contains_key("x-amz-version-id"));
    assert!(objects.asked().contains(&"get_object_info records archive".to_string()));
    let writes = objects.put_writes.lock();
    assert!(writes[0].options.version_suspended);
    assert_eq!(writes[0].bytes, payload.as_ref());
    assert!(matches!(cleanup.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)));
}

#[tokio::test]
async fn a_plain_put_without_content_md5_keeps_the_content_etag_in_strict_mode() {
    let payload = Bytes::from_static(b"warehouse record");
    let want = hex::encode(Md5::digest(&payload));
    for strict in [false, true] {
        let (mut request, objects, _) = request(payload.clone(), &payload, false, &[]);
        request.headers.remove("content-md5");
        let prepared = request.extensions.get_mut::<Prepared>().unwrap();
        Arc::make_mut(&mut prepared.head).headers.remove("content-md5");
        prepared.state.cells.rt.server_ctxt.write().strict_s3_compat = strict;

        Adapter.put_object(request).await.unwrap();

        let writes = objects.put_writes.lock();
        assert_eq!(writes[0].bytes, payload.as_ref());
        if strict {
            assert_eq!(writes[0].etag, want);
        } else {
            let token = writes[0].etag.strip_suffix("-1").unwrap_or(&writes[0].etag);
            assert_eq!(hex::decode(token).unwrap().len(), 16);
            assert_ne!(token, want);
        }
    }
}

#[tokio::test]
async fn put_verifies_and_returns_the_checksum_from_an_aws_chunked_upload_trailer() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::internal::hash;
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    let payload = "archived manifest";
    for (check_bytes, matches) in [(payload.as_bytes(), true), (b"older manifest".as_slice(), false)] {
        let checksum = hash::new_checksum_from_data(hash::CHECKSUM_CRC32, check_bytes)
            .unwrap()
            .encoded;
        let wire_bytes = Bytes::from(format!(
            "{:x}\r\n{payload}\r\n0\r\nx-amz-checksum-crc32:{checksum}\r\n\r\n",
            payload.len()
        ));
        let data = Bytes::from_static(payload.as_bytes());
        let (template, objects, notifier) = request(data, payload.as_bytes(), false, &[]);
        let state = Prepared::of(&template.extensions).state;
        let request = signed_peer_request(
            state,
            SignRequest {
                method: "PUT".into(),
                host: "s3.example".into(),
                path: "/records/archive".into(),
                headers: vec![
                    ("content-encoding".into(), "aws-chunked".into()),
                    (
                        "x-amz-content-sha256".into(),
                        "STREAMING-UNSIGNED-PAYLOAD-TRAILER".into(),
                    ),
                    ("x-amz-decoded-content-length".into(), payload.len().to_string()),
                    ("x-amz-trailer".into(), "x-amz-checksum-crc32".into()),
                ],
                ..Default::default()
            },
            wire_bytes,
        );

        let response = crate::stack::build(state, crate::front::service(state))
            .oneshot(request)
            .await
            .unwrap();
        let (head, body) = response.into_parts();
        let body = axum::body::to_bytes(body, 4096).await.unwrap();
        let response_xml = String::from_utf8_lossy(&body);

        if matches {
            assert_eq!(head.status, http::StatusCode::OK, "{response_xml}");
            assert_eq!(head.headers["x-amz-checksum-crc32"], checksum.as_str());
            assert_eq!(objects.put_writes.lock()[0].bytes, payload.as_bytes());
        } else {
            assert_eq!(head.status, http::StatusCode::BAD_REQUEST, "{response_xml}");
            assert!(
                response_xml.contains("<Code>XAmzContentChecksumMismatch</Code>"),
                "{response_xml}"
            );
            assert!(objects.put_writes.lock().is_empty());
            assert!(notifier.calls.lock().is_empty());
        }
    }
}

#[tokio::test]
async fn a_replica_put_retries_an_unreadable_version_and_then_updates_its_tags() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_ctx::Ctx;
    use s3lite_services::cmd::{current_replication_stats, new_replication_stats};
    use s3lite_services::internal::bucket::versioning;
    use s3lite_services::internal::http as xhttp;
    use s3lite_services::s3_client::signer::SignRequest;
    use s3lite_time::Timestamp;
    use s3lite_types::cmd::InsufficientReadQuorum;
    use s3lite_types::reloc::replication::{REPLICA_STATUS, TAGGING_TIMESTAMP};
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
    use tower::ServiceExt as _;

    const VERSION: &str = "9642f051-6a72-4f31-8db8-f770af4751fc";
    let body = Bytes::from_static(b"weekly report");
    let etag = hex::encode(Md5::digest(&body));
    let mtime = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let tagging_time = Timestamp::from_unix(1_700_000_060, 0).unwrap();
    let stamp_key = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
    let (template, objects, notifier) = request_with_storage(body.clone(), &body, false, &[], |objects| {
        objects.object = Some(ObjectInfo {
            bucket: "records".into(),
            name: "archive".into(),
            version_id: VERSION.into(),
            e_tag: etag.clone(),
            mod_time: mtime,
            user_tags: "review=draft".into(),
            user_defined: [(stamp_key.clone(), mtime.to_rfc3339_nano())].into_iter().collect(),
            ..Default::default()
        });
        objects.written.version_id = VERSION.into();
    });
    let state = Prepared::of(&template.extensions).state;
    let background = Ctx::background().child();
    background.cancel();
    *state.repl.replication_stats.write() = Some(new_replication_stats(state, &background, objects.clone()));
    state
        .buckets
        .bucket_versioning_sys
        .svc_set(Some(Arc::new(ScriptMetadata {
            versioning: Some(versioning::Versioning {
                status: versioning::ENABLED.into(),
                ..Default::default()
            }),
            ..Default::default()
        })));
    let request = || signed_peer_request(
        state,
        SignRequest {
            method: "PUT".into(),
            host: "s3.example".into(),
            path: "/records/archive".into(),
            query: vec![("versionId".into(), VERSION.into())],
            headers: vec![
                (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
                (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
                (xhttp::SRV_SOURCE_M_TIME.get().into(), mtime.to_rfc3339_nano()),
                (xhttp::SRV_SOURCE_E_TAG.get().into(), etag.clone()),
                (
                    xhttp::SRV_SOURCE_TAGGING_TIMESTAMP.get().into(),
                    tagging_time.to_rfc3339_nano(),
                ),
                (xhttp::AMZ_OBJECT_TAGGING.into(), "review=approved".into()),
            ],
        },
        body.clone(),
    );

    let service = crate::stack::build(state, crate::front::service(state));
    *objects.object_info_error.lock() = Some(InsufficientReadQuorum { bucket: "records".into(), object: "archive".into(), ..Default::default() }.into());

    let failed = service.clone().oneshot(request()).await.unwrap();

    assert_eq!(failed.status(), http::StatusCode::SERVICE_UNAVAILABLE);
    assert!(objects.put_writes.lock().is_empty());
    assert_eq!(current_replication_stats(&state.repl).get_value("records").replica_count, 0);
    assert!(notifier.calls.lock().is_empty());

    let response = service.oneshot(request()).await.unwrap();

    assert_eq!(response.status(), http::StatusCode::OK);
    assert_eq!(response.headers()["x-amz-version-id"], VERSION);
    let writes = objects.put_writes.lock();
    let [stored] = writes.as_slice() else {
        panic!("expected the new tags to be written");
    };
    assert_eq!(stored.bytes, body.as_ref());
    assert_eq!(stored.options.version_id, VERSION);
    assert_eq!(stored.options.m_time, mtime);
    assert_eq!(stored.options.preserve_e_tag, etag);
    assert!(stored.options.replica_lock_reconcile);
    assert_eq!(stored.options.user_defined[&stamp_key], tagging_time.to_rfc3339_nano());
    assert_eq!(
        stored.options.user_defined[xhttp::AMZ_OBJECT_TAGGING],
        "review=approved"
    );
    assert_eq!(
        stored.options.user_defined[&format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICA_STATUS}")],
        "REPLICA"
    );
    let stats = current_replication_stats(&state.repl).get_value("records");
    assert_eq!((stats.replica_count, stats.replica_size), (1, body.len() as i64));
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn replication_permission_probes_and_unauthorized_replica_writes_leave_storage_untouched() {
    use s3lite_services::internal::http as xhttp;
    use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_REPLICATION_PERMISSION_CHECK_ERROR};

    let payload = Bytes::from_static(b"report");
    for (header, expected) in [
        (
            (xhttp::SRV_SOURCE_REPLICATION_CHECK.get(), "true"),
            ERR_REPLICATION_PERMISSION_CHECK_ERROR,
        ),
        ((xhttp::AMZ_BUCKET_REPLICATION_STATUS, "REPLICA"), ERR_ACCESS_DENIED),
    ] {
        let (request, objects, notifier) = request(payload.clone(), &payload, false, &[header]);

        let error = Adapter.put_object(request).await.unwrap_err();

        assert_eq!(error.code(), crate::errors::from_code(expected).code());
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn putting_data_with_a_legal_hold_requires_both_write_permissions() {
    use s3lite_services::internal::bucket::object::lock::Retention;
    use s3lite_services::internal::http as xhttp;
    use s3lite_services::pkg::policy;

    let payload = Bytes::from_static(b"record under review");
    let (request, objects, notifier) = request(
        payload.clone(),
        &payload,
        false,
        &[(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")],
    );
    let state = Prepared::of(&request.extensions).state;
    state
        .buckets
        .bucket_object_lock_sys
        .svc_set(Some(Arc::new(ScriptMetadata {
            object_lock_retention: Some(Retention {
                lock_enabled: true,
                ..Default::default()
            }),
            ..Default::default()
        })));
    state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        only: Some(vec![policy::PUT_OBJECT_ACTION]),
        ..Default::default()
    })));

    let error = Adapter.put_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert!(objects.put_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn put_preserves_the_payload_etag_and_user_metadata_through_compression() {
    let payload = Bytes::from("stored record\n".repeat(1024));
    let plain_etag = hex::encode(Md5::digest(&payload));
    let compression_key = format!("{RESERVED_METADATA_PREFIX}compression");
    let length_key = format!("{RESERVED_METADATA_PREFIX}actual-size");
    for compression in [false, true] {
        let (request, objects, notifier) = request(payload.clone(), &payload, compression, &[]);

        let response = Adapter.put_object(request).await.unwrap();

        assert_eq!(response.output.e_tag.unwrap().value(), plain_etag);
        assert_eq!(objects.asked(), ["put_object archive"]);
        let writes = objects.put_writes.lock();
        assert_eq!(writes.len(), 1);
        let write = &writes[0];
        assert_eq!(write.etag, plain_etag);
        assert_eq!(write.options.user_defined["X-Amz-Meta-Category"], "archive");
        if compression {
            assert!(!write.bytes.is_empty());
            assert!(write.bytes.len() < payload.len());
            assert_eq!(write.options.user_defined[&compression_key], COMPRESSION_ALGORITHM_V2);
            assert_eq!(write.options.user_defined[&length_key], payload.len().to_string());
        } else {
            assert_eq!(write.bytes, payload.as_ref());
            assert!(!write.options.user_defined.contains_key(&compression_key));
        }
        assert_eq!(
            *notifier.calls.lock(),
            [format!("deliver_entry {}", event::OBJECT_CREATED_PUT)]
        );
    }
}

#[tokio::test]
async fn put_reports_the_digest_mismatch_while_storage_reads_the_body() {
    let payload = Bytes::from_static(b"changed record");
    let (request, objects, notifier) = request(payload, b"signed record", false, &[]);

    let error = Adapter.put_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::BadDigest);
    assert_eq!(objects.asked(), ["put_object archive"]);
    assert!(objects.put_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn put_returns_the_stored_checksum_version_and_expiry_and_announces_many_versions() {
    use s3lite_services::internal::{
        bucket::{lifecycle, versioning::Versioning},
        hash,
    };
    use s3lite_time::Timestamp;
    use std::sync::atomic::Ordering;

    const VERSION: &str = "2bcbecb7-b4ca-4df3-adbf-a268db2311b8";
    let payload = Bytes::from_static(b"archived report");
    let mut checksum = hash::new_checksum_from_data(hash::CHECKSUM_CRC32, &payload).unwrap();
    let sent_checksum = checksum.encoded.clone();
    let (request, _, notifier) = request_with_storage(
        payload.clone(),
        &payload,
        false,
        &[("x-amz-checksum-crc32", &sent_checksum)],
        |objects| {
            objects.written.version_id = VERSION.into();
            objects.written.num_versions = 3;
            objects.written.is_latest = true;
            objects.written.size = payload.len() as i64;
            objects.written.mod_time = Timestamp::parse_rfc3339("2026-11-26T12:40:00Z").unwrap();
            objects.written.checksum = checksum.append_to(Vec::new(), None);
        },
    );
    let xml = b"<LifecycleConfiguration><Rule><ID>archive-expiry</ID><Filter><Prefix/></Filter><Status>Enabled</Status><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
    let policy = lifecycle::parse_lifecycle_config(xml.as_slice()).unwrap();
    let state = Prepared::of(&request.extensions).state;
    state.scanner.scanner_excess_object_versions.store(2, Ordering::SeqCst);
    let metadata = Arc::new(ScriptMetadata {
        lifecycle: Some(policy),
        versioning: Some(Versioning {
            status: "Enabled".into(),
            ..Default::default()
        }),
        ..Default::default()
    });
    state.buckets.bucket_metadata_sys.svc_set(Some(metadata.clone()));
    state.buckets.bucket_versioning_sys.svc_set(Some(metadata));

    let response = Adapter.put_object(request).await.unwrap();

    assert_eq!(response.headers["x-amz-version-id"], VERSION);
    assert_eq!(response.headers["x-amz-checksum-crc32"], checksum.encoded);
    assert_eq!(
        response.headers["x-amz-expiration"],
        "expiry-date=\"Sun, 27 Dec 2026 00:00:00 GMT\", rule-id=\"archive-expiry\""
    );
    assert_eq!(
        *notifier.calls.lock(),
        [
            format!("deliver_entry {}", event::OBJECT_CREATED_PUT),
            format!("deliver_entry {}", event::OBJECT_MANY_VERSIONS),
        ]
    );
}

#[tokio::test]
async fn put_rejects_invalid_request_headers_before_writing() {
    let payload = Bytes::from_static(b"new record");
    for (name, invalid, code) in [
        ("content-md5", "not-base64", ERR_INVALID_DIGEST),
        ("x-amz-storage-class", "INVALID_CLASS", ERR_INVALID_STORAGE_CLASS),
        ("x-amz-checksum-sha256", "not-base64", ERR_INVALID_CHECKSUM),
    ] {
        let (request, objects, notifier) = request(payload.clone(), &payload, false, &[(name, invalid)]);

        let error = Adapter.put_object(request).await.unwrap_err();

        assert_eq!(error.code(), crate::errors::from_code(code).code());
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn put_rejects_object_tags_containing_an_invalid_character_before_storage() {
    let payload = Bytes::from_static(b"archived report");
    let (request, objects, notifier) = request(
        payload.clone(),
        &payload,
        false,
        &[("x-amz-tagging", "project=broken%00tag")],
    );

    let error = Adapter.put_object(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "InvalidTag");
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_compressed_put_checks_the_digest_headers_before_opening_storage() {
    let payload = Bytes::from(b"periodic report\n".repeat(1024));
    let invalid_checksum = crate::errors::from_code(ERR_INVALID_CHECKSUM);
    for (header, value, code) in [
        ("x-amz-content-sha256", "not-hexadecimal", "XAmzContentSHA256Mismatch"),
        ("x-amz-checksum-crc32", "not-base64", invalid_checksum.code().as_str()),
    ] {
        let (request, objects, notifier) = request(payload.clone(), &payload, true, &[(header, value)]);

        let error = Adapter.put_object(request).await.unwrap_err();

        assert_eq!(error.code().as_str(), code);
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn the_put_policy_uses_the_submitted_object_tags_before_opening_storage() {
    use s3lite_services::cmd::new_policy_sys_over;
    use s3lite_services::internal::http as xhttp;
    use s3lite_services::pkg::policy;

    let policy = policy::parse_bucket_policy_config(
        br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},
            "Action":"s3:PutObject","Resource":"arn:aws:s3:::records/*",
            "Condition":{"StringEquals":{"s3:RequestObjectTag/classification":"published"}}}]}"#.as_slice(),
        "records",
    ).unwrap();
    let payload = Bytes::from_static(b"published report");
    for (tags, accepted) in [("classification=internal", false), ("classification=published", true)] {
        let (request, objects, notifier) = request(payload.clone(), &payload, false, &[("x-amz-tagging", tags)]);
        let buckets = &Prepared::of(&request.extensions).state.buckets;
        buckets.bucket_metadata_sys.svc_set(Some(Arc::new(ScriptMetadata {
            policy: Some(policy.clone()), ..Default::default()
        })));
        buckets.policy_sys.svc_set(Some(Arc::new(new_policy_sys_over(&buckets.bucket_metadata_sys))));

        let outcome = Adapter.put_object(request).await;

        if accepted {
            outcome.unwrap();
            let writes = objects.put_writes.lock();
            assert_eq!(writes.len(), 1);
            assert_eq!(writes[0].bytes, payload.as_ref());
            assert_eq!(writes[0].options.user_defined[xhttp::AMZ_OBJECT_TAGGING], tags);
        } else {
            assert_eq!(outcome.unwrap_err().code(), &s3s::S3ErrorCode::AccessDenied);
            assert!(objects.asked().is_empty());
            assert!(notifier.calls.lock().is_empty());
        }
    }
}

#[tokio::test]
async fn put_rejects_unknown_or_oversized_lengths_before_writing() {
    let payload = Bytes::from_static(b"new record");
    for (length, code) in [
        (None, ERR_MISSING_CONTENT_LENGTH),
        (Some((5_i64 << 40) + 1), ERR_ENTITY_TOO_LARGE),
    ] {
        let (mut request, objects, notifier) = request(payload.clone(), &payload, false, &[]);
        request.input.content_length = length;

        let error = Adapter.put_object(request).await.unwrap_err();

        assert_eq!(error.code(), crate::errors::from_code(code).code());
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn put_returns_not_implemented_for_append_before_writing() {
    let payload = Bytes::from_static(b"new record");
    let (mut request, objects, notifier) = request(payload.clone(), &payload, false, &[]);
    request.input.write_offset_bytes = Some(3);

    let error = Adapter.put_object(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_NOT_IMPLEMENTED).code());
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_bad_body_stream_is_mapped_to_its_s3_error_and_never_saved() {
    use s3s::stream::aws_chunked_stream::AwsChunkedStreamError;
    use s3s::stream::upload_stream::UploadStreamError;

    async fn assert_rejected(failure: impl std::error::Error + Send + Sync + 'static, code: &str) {
        let payload = Bytes::from_static(b"new record");
        let (mut request, objects, notifier) = request(payload.clone(), &payload, false, &[]);
        request.input.body = Some(StreamingBlob::wrap(futures::stream::iter([Err(failure)])));

        let error = Adapter.put_object(request).await.unwrap_err();

        assert_eq!(error.code().as_str(), code);
        assert_eq!(objects.asked(), ["put_object archive"]);
        assert!(objects.put_writes.lock().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }

    assert_rejected(UploadStreamError::Incomplete, "IncompleteBody").await;
    assert_rejected(UploadStreamError::Sha256Mismatch, "XAmzContentSHA256Mismatch").await;
    assert_rejected(AwsChunkedStreamError::SignatureMismatch, "SignatureDoesNotMatch").await;
}

#[tokio::test]
async fn sse_s3_stores_encrypted_bytes_and_the_key_can_be_unsealed_from_object_metadata() {
    let payload = Bytes::from_static(b"confidential archive");
    let (request, objects, _) = request(
        payload.clone(),
        &payload,
        false,
        &[("x-amz-server-side-encryption", "AES256")],
    );
    let state = Prepared::of(&request.extensions).state;
    let kms = kms::new_builtin("archive-key", &[7; 32]).unwrap();
    *state.cells.cfg.kms.write() = Some(Arc::from(kms));

    Adapter.put_object(request).await.unwrap();

    let (encrypted, metadata) = {
        let writes = objects.put_writes.lock();
        assert_eq!(writes.len(), 1);
        (writes[0].bytes.clone(), writes[0].options.user_defined.clone())
    };
    assert_ne!(encrypted, payload.as_ref());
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
    assert_eq!(plain, payload.as_ref());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sse_s3_with_compression_keeps_the_logical_bytes_readable() {
    use s3lite_services::cmd::{COMP_MIN_INDEX_SIZE, ObjectInfoCompressionIndex, new_get_object_reader};
    use tokio::io::AsyncReadExt as _;

    let payload = Bytes::from(vec![b'a'; COMP_MIN_INDEX_SIZE as usize + 1]);
    let (request, objects, _) = request(
        payload.clone(),
        &payload,
        true,
        &[("x-amz-server-side-encryption", "AES256")],
    );
    let state = Prepared::of(&request.extensions).state;
    state.cells.cfg.compress_config.write().allow_encrypted = true;
    *state.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("archive-key", &[7; 32]).unwrap()));

    let response = Adapter.put_object(request).await.unwrap();

    assert_eq!(response.headers["x-amz-server-side-encryption"], "AES256");
    let (bytes, metadata, index) = {
        let writes = objects.put_writes.lock();
        let [write] = writes.as_slice() else {
            panic!("expected a single stored object")
        };
        assert!(write.bytes.len() < payload.len());
        let callback = write.options.index_cb.as_ref().expect("compressed storage has an index");
        (write.bytes.clone(), write.options.user_defined.clone(), callback())
    };
    assert!(crypto::S3.is_encrypted(&metadata));
    assert_eq!(metadata[&format!("{RESERVED_METADATA_PREFIX}compression")], COMPRESSION_ALGORITHM_V2);
    let info = ObjectInfo {
        bucket: "records".into(),
        name: "archive".into(),
        size: bytes.len() as i64,
        user_defined: metadata,
        ..Default::default()
    };
    assert_eq!(info.get_actual_size().unwrap(), payload.len() as i64);
    let request_headers = http::HeaderMap::new();
    let unsealed_index = info.compression_index_decrypt(state.host_ports(), &index, &request_headers).await.unwrap();
    assert!(!unsealed_index.is_empty());
    assert_ne!(index, unsealed_index);
    let (mut open, offset, length) = new_get_object_reader(
        state.host_ports(), None, info, &Default::default(), &request_headers,
    ).await.unwrap();
    assert_eq!((offset, length), (0, bytes.len() as i64));
    let mut reader = open(Box::new(Cursor::new(bytes)), &request_headers, Vec::new()).await.unwrap();
    let mut restored = Vec::new();
    reader.read_to_end(&mut restored).await.unwrap();
    assert_eq!(restored.as_slice(), payload.as_ref());
}

#[tokio::test]
async fn a_kms_put_returns_the_selected_key_and_stores_decryptable_bytes() {
    use s3lite_services::internal::http as xhttp;

    let payload = Bytes::from_static(b"managed archive");
    let context = STANDARD.encode(br#"{"class":"archive"}"#);
    let (request, objects, _) = request(
        payload.clone(),
        &payload,
        false,
        &[
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"),
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "archive-key"),
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, &context),
        ],
    );
    let state = Prepared::of(&request.extensions).state;
    *state.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("archive-key", &[31; 32]).unwrap()));

    let response = Adapter.put_object(request).await.unwrap();

    assert_eq!(response.headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], "aws:kms");
    assert_eq!(
        response.headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID],
        "arn:aws:kms:archive-key"
    );
    assert_eq!(response.headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT], context);
    let (encrypted, metadata) = {
        let writes = objects.put_writes.lock();
        (writes[0].bytes.clone(), writes[0].options.user_defined.clone())
    };
    assert_ne!(encrypted, payload.as_ref());
    assert!(crypto::S3KMS.is_encrypted(&metadata));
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
    assert_eq!(plain, payload.as_ref());
}

#[tokio::test]
async fn managed_encryption_refuses_a_write_when_the_kms_is_unavailable() {
    use s3lite_types::reloc::api_errors::ERR_KMS_NOT_CONFIGURED;

    let payload = Bytes::from_static(b"managed archive");
    let (request, objects, notifier) = request(
        payload.clone(),
        &payload,
        false,
        &[("x-amz-server-side-encryption", "aws:kms")],
    );

    let error = Adapter.put_object(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_KMS_NOT_CONFIGURED).code());
    assert!(objects.asked().is_empty());
    assert!(objects.put_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_customer_key_is_not_stored_and_the_response_echoes_its_digest() {
    use s3lite_services::internal::http as xhttp;

    let payload = Bytes::from_static(b"private record");
    let customer_key = [59; 32];
    let encoded_key = STANDARD.encode(customer_key);
    let digest = STANDARD.encode(Md5::digest(customer_key));
    let supplied = [
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, encoded_key.as_str()),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, digest.as_str()),
    ];
    let (mut request, objects, _) = request(payload.clone(), &payload, false, &supplied);
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).secure = true;
    let state = prepared.state;

    let response = Adapter.put_object(request).await.unwrap();

    assert_eq!(
        response.headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM],
        "AES256"
    );
    assert_eq!(
        response.headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5],
        digest
    );
    assert!(
        !response
            .headers
            .contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY)
    );
    let writes = objects.put_writes.lock();
    let metadata = &writes[0].options.user_defined;
    assert!(crypto::SSEC.is_encrypted(metadata));
    assert!(
        !metadata
            .keys()
            .any(|name| name.eq_ignore_ascii_case(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY))
    );
    let bytes = writes[0].bytes.clone();
    let metadata = metadata.clone();
    drop(writes);
    let key = decrypt_object_meta_with(state.host_ports(), &customer_key, "records", "archive", &metadata)
        .await
        .unwrap();
    let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(
        Cursor::new(bytes),
        sio::Config {
            key,
            ..Default::default()
        },
    )
    .unwrap();
    let mut plain = Vec::new();
    reader.read_to_end(&mut plain).unwrap();
    assert_eq!(plain, payload.as_ref());
}

#[tokio::test]
async fn a_put_cannot_supply_copy_source_encryption_parameters() {
    use s3lite_types::reloc::api_errors::ERR_INVALID_ENCRYPTION_PARAMETERS;

    let payload = Bytes::from_static(b"new object data");
    let key = [17; 32];
    let (request, objects, notifier) = request(
        payload.clone(), &payload, false,
        &[
            ("x-amz-server-side-encryption", "AES256"),
            ("x-amz-copy-source-server-side-encryption-customer-algorithm", "AES256"),
            ("x-amz-copy-source-server-side-encryption-customer-key", &STANDARD.encode(key)),
            ("x-amz-copy-source-server-side-encryption-customer-key-md5", &STANDARD.encode(Md5::digest(key))),
        ],
    );

    let error = Adapter.put_object(request).await.unwrap_err();

    assert_eq!(error.code(), crate::errors::from_code(ERR_INVALID_ENCRYPTION_PARAMETERS).code());
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn put_rejects_combining_a_customer_key_with_managed_encryption() {
    use s3lite_services::internal::http as xhttp;

    let payload = Bytes::from_static(b"private record");
    let customer_key = [73; 32];
    let encoded_key = STANDARD.encode(customer_key);
    let digest = STANDARD.encode(Md5::digest(customer_key));
    let (mut request, objects, notifier) = request(
        payload.clone(),
        &payload,
        false,
        &[
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256"),
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &encoded_key),
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &digest),
        ],
    );
    Arc::make_mut(&mut request.extensions.get_mut::<Prepared>().unwrap().head).secure = true;

    let error = Adapter.put_object(request).await.unwrap_err();

    let incompatible = crate::errors::from_code(s3lite_types::reloc::api_errors::ERR_INCOMPATIBLE_ENCRYPTION_METHOD);
    assert_eq!(error.code(), incompatible.code());
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}
