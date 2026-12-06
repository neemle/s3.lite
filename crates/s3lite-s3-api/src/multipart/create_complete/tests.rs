use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::s3::Adapter;
use http::{HeaderMap, Method, StatusCode};
use s3lite_services::cmd::{new_bucket_sse_config_sys, new_tier_config_mgr};
use s3lite_types::cmd::{InvalidUploadID, NewMultipartUploadResult, ObjectInfo};
use s3lite_types::reloc::api_errors::{ERR_INVALID_CHECKSUM, ERR_INVALID_STORAGE_CLASS};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3s::dto::CompletedMultipartUpload;
use s3s::{S3, S3ErrorCode};
use std::sync::Arc;

const BUCKET: &str = "records";
const KEY: &str = "archive";
const UPLOAD: &str = "upload-1";
const PART_ETAG: &str = "5d41402abc4b2a76b9719d911017c592";
const COMPLETED_ETAG: &str = "616b22817b80eed9f65c3aa38cd29054-2";

fn request<T>(
    api: &str,
    method: Method,
    uri: &str,
    headers: HeaderMap,
    input: T,
    objects: ScriptedObjects,
) -> (S3Request<T>, Arc<ScriptedObjects>) {
    let (request, objects, _) = request_with_metadata(
        api,
        (BUCKET, KEY),
        method,
        uri,
        headers,
        input,
        objects,
        ScriptPolicy::default(),
        ScriptMetadata {
            object_lock_retention: Some(Default::default()),
            ..Default::default()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    *state.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*encryption));
    *state.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports())));
    (request, objects)
}

#[tokio::test]
async fn create_returns_the_upload_and_checksum_selected_by_storage() {
    let (request, objects) = request(
        "CreateMultipartUpload",
        Method::POST,
        "/records/archive?uploads",
        headers(&[
            ("x-amz-checksum-algorithm", "SHA256"),
            ("x-amz-checksum-type", "COMPOSITE"),
        ]),
        CreateMultipartUploadInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            ..Default::default()
        },
        ScriptedObjects {
            new_upload: NewMultipartUploadResult {
                upload_id: UPLOAD.into(),
                checksum_algo: "SHA256".into(),
                checksum_type: "COMPOSITE".into(),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let response = Adapter.create_multipart_upload(request).await.unwrap().output;

    assert_eq!(response.bucket.as_deref(), Some(BUCKET));
    assert_eq!(response.key.as_deref(), Some(KEY));
    assert_eq!(response.upload_id.as_deref(), Some(UPLOAD));
    assert_eq!(response.checksum_algorithm.unwrap().as_str(), "SHA256");
    assert_eq!(response.checksum_type.unwrap().as_str(), "COMPOSITE");
    assert!(
        objects
            .asked()
            .iter()
            .any(|call| call.starts_with("new_multipart_upload"))
    );
}

#[tokio::test]
async fn multipart_initiation_only_creates_an_upload_when_the_storage_precondition_holds() {
    let current = ObjectInfo {
        bucket: BUCKET.into(),
        name: KEY.into(),
        e_tag: PART_ETAG.into(),
        mod_time: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap(),
        ..Default::default()
    };
    for (condition, existing, expected) in [
        ("if-none-match", Some(current), S3ErrorCode::PreconditionFailed),
        ("if-match", None, S3ErrorCode::NoSuchKey),
    ] {
        let (request, objects) = request(
            "CreateMultipartUpload",
            Method::POST,
            "/records/archive?uploads",
            headers(&[(condition, PART_ETAG)]),
            CreateMultipartUploadInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
            ScriptedObjects { object: existing, ..Default::default() },
        );

        let error = Adapter.create_multipart_upload(request).await.unwrap_err();

        assert_eq!(error.code(), &expected);
        if expected == S3ErrorCode::PreconditionFailed {
            assert_eq!(error.headers().unwrap()[http::header::ETAG], format!("\"{PART_ETAG}\""));
        }
        assert_eq!(objects.asked(), ["new_multipart_upload records archive"]);
        assert!(objects.new_upload_options.lock().is_empty());
    }
}

#[tokio::test]
async fn local_multipart_uploads_record_only_matching_replication_targets() {
    use s3lite_ctx::Ctx;
    use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper};
    use s3lite_services::cmd::{TargetClient, new_bucket_target_sys};
    use s3lite_services::internal::bucket::{replication, versioning};
    use s3lite_services::s3_client;
    use s3lite_types::reloc::replication::{REPLICATION_STATUS, REPLICATION_TIMESTAMP};
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;

    struct NoRequests;

    #[async_trait::async_trait]
    impl RoundTripper for NoRequests {
        async fn round_trip_streaming(&self, _: http::Request<ReqBody>) -> anyhow::Result<http::Response<ReqBody>> {
            panic!("initiating a multipart upload must not contact the replication target");
        }
    }

    const ARN: &str = "arn:s3lite:replication:us-east-1:records-peer:backup";
    const PEER: &str = "replica.example:9000";
    let xml = format!(
        "<ReplicationConfiguration><Role>{ARN}</Role><Rule><ID>reports</ID><Status>Enabled</Status>\
         <Priority>1</Priority><Filter><Tag><Key>class</Key><Value>report</Value></Tag></Filter>\
         <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication>\
         <Destination><Bucket>{ARN}</Bucket></Destination></Rule></ReplicationConfiguration>"
    );
    let config = replication::parse_config(&mut xml.as_bytes()).unwrap();
    let status = format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_STATUS}");
    let timestamp = format!("{RESERVED_METADATA_PREFIX_LOWER}{REPLICATION_TIMESTAMP}");
    for (tag, pending) in [("class=report", true), ("class=temporary", false)] {
        let (request, objects) = request(
            "CreateMultipartUpload",
            Method::POST,
            "/records/archive?uploads",
            headers(&[(xhttp::AMZ_OBJECT_TAGGING, tag)]),
            CreateMultipartUploadInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
            ScriptedObjects {
                new_upload: NewMultipartUploadResult { upload_id: UPLOAD.into(), ..Default::default() },
                ..Default::default()
            },
        );
        let state = Prepared::of(&request.extensions).state;
        let metadata = Arc::new(ScriptMetadata {
            replication: Some(config.clone()),
            versioning: Some(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() }),
            ..Default::default()
        });
        state.buckets.bucket_versioning_sys.svc_set(Some(metadata.clone()));
        state.buckets.bucket_metadata_sys.svc_set(Some(metadata));
        let background = Ctx::background().child();
        background.cancel();
        let registry = new_bucket_target_sys(background, state);
        let client = s3_client::new(PEER, s3_client::Options {
            region: "us-east-1".into(),
            transport: Some(Arc::new(NoRequests) as Arc<dyn RoundTripper>),
            ..Default::default()
        }).unwrap();
        registry.arn_remotes_map.lock().entry(ARN.into()).or_default().client = Some(Arc::new(TargetClient {
            client,
            health_check_duration: std::time::Duration::from_secs(30),
            bucket: "backup".into(),
            replicate_sync: false,
            storage_class: String::new(),
            disable_proxy: false,
            arn: ARN.into(),
            reset_id: String::new(),
            endpoint: PEER.into(),
            secure: false,
        }));
        state.repl.bucket_target_sys.svc_set(Some(registry));

        let response = Adapter.create_multipart_upload(request).await.unwrap();

        assert_eq!(response.output.upload_id.as_deref(), Some(UPLOAD));
        let uploads = objects.new_upload_options.lock();
        let [upload] = uploads.as_slice() else {
            panic!("expected one upload");
        };
        assert!(upload.versioned);
        assert_eq!(upload.user_defined[xhttp::AMZ_OBJECT_TAGGING], tag);
        if pending {
            assert_eq!(upload.user_defined[&status], format!("{ARN}=PENDING;"));
            let stamped = s3lite_time::Timestamp::parse_rfc3339(&upload.user_defined[&timestamp]).unwrap();
            assert!(!stamped.is_zero());
        } else {
            assert!(!upload.user_defined.contains_key(&status));
            assert!(!upload.user_defined.contains_key(&timestamp));
        }
    }
}

#[tokio::test]
async fn a_replica_multipart_upload_records_the_source_tag_time_and_preserves_newer_retention() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::internal::bucket::object::lock::Retention;
    use s3lite_services::internal::bucket::versioning;
    use s3lite_services::s3_client::signer::SignRequest;
    use s3lite_types::cmd::InsufficientReadQuorum;
    use s3lite_types::reloc::replication::{OBJECT_LOCK_RETENTION_TIMESTAMP, TAGGING_TIMESTAMP};
    use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
    use tower::ServiceExt as _;

    const VERSION: &str = "be465834-b96e-46d1-bbcf-b389c2f9aa63";
    const STALE_UPDATE: &str = "2025-01-02T03:04:05Z";
    const ACCEPTED_UPDATE: &str = "2025-02-03T04:05:06Z";
    const RETAIN_UNTIL: &str = "2035-02-03T04:05:06Z";
    let retention_key = format!("{RESERVED_METADATA_PREFIX_LOWER}{OBJECT_LOCK_RETENTION_TIMESTAMP}");
    let (template, objects) = request(
        "CreateMultipartUpload",
        Method::POST,
        "/records/archive?uploads",
        HeaderMap::new(),
        CreateMultipartUploadInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            ..Default::default()
        },
        ScriptedObjects {
            object: Some(ObjectInfo {
                bucket: BUCKET.into(),
                name: KEY.into(),
                version_id: VERSION.into(),
                user_defined: [
                    (retention_key.clone(), ACCEPTED_UPDATE.into()),
                    (xhttp::AMZ_OBJECT_LOCK_MODE.to_ascii_lowercase(), "GOVERNANCE".into()),
                    (
                        xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_ascii_lowercase(),
                        RETAIN_UNTIL.into(),
                    ),
                ]
                .into_iter()
                .collect(),
                ..Default::default()
            }),
            new_upload: NewMultipartUploadResult {
                upload_id: UPLOAD.into(),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let state = Prepared::of(&template.extensions).state;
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
    let request = || signed_peer_request(
        state,
        SignRequest {
            method: "POST".into(),
            host: "s3.example".into(),
            path: "/records/archive".into(),
            query: vec![("uploads".into(), String::new()), ("versionId".into(), VERSION.into())],
            headers: vec![
                (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
                (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
                (xhttp::SRV_SOURCE_TAGGING_TIMESTAMP.get().into(), ACCEPTED_UPDATE.into()),
                (xhttp::SRV_SOURCE_OBJECT_RETENTION_TIMESTAMP.get().into(), STALE_UPDATE.into()),
                (xhttp::AMZ_OBJECT_TAGGING.into(), "class=report".into()),
            ],
        },
        bytes::Bytes::new(),
    );

    let service = crate::stack::build(state, crate::front::service(state));
    *objects.object_info_error.lock() = Some(InsufficientReadQuorum::default().into());

    let refused = service.clone().oneshot(request()).await.unwrap();

    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = axum::body::to_bytes(refused.into_body(), 4096).await.unwrap();
    let code = from_code(s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_READ);
    assert!(String::from_utf8_lossy(&body).contains(&format!("<Code>{}</Code>", code.code().as_str())));
    assert!(objects.new_upload_options.lock().is_empty());

    let response = service.oneshot(request()).await.unwrap();

    let (head, body) = response.into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();
    assert_eq!(head.status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let uploads = objects.new_upload_options.lock();
    let [upload] = uploads.as_slice() else {
        panic!("expected one upload");
    };
    assert_eq!(upload.version_id, VERSION);
    assert!(upload.replication_request);
    assert_eq!(upload.user_defined[&retention_key], ACCEPTED_UPDATE);
    assert_eq!(
        upload.user_defined[&xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_ascii_lowercase()],
        RETAIN_UNTIL
    );
    assert_eq!(upload.user_defined[xhttp::AMZ_OBJECT_TAGGING], "class=report");
    assert_eq!(
        upload.user_defined[&format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}")],
        ACCEPTED_UPDATE,
    );
}

#[test]
fn a_completion_reports_the_stored_checksum_type_with_its_digest() {
    let checksum = hash::new_checksum_from_data(hash::CHECKSUM_CRC32, b"report content").unwrap();
    let checksums = HashMap::from([
        (xhttp::AMZ_CHECKSUM_TYPE.into(), "FULL_OBJECT".into()),
        (hash::CHECKSUM_CRC32.string(), checksum.encoded.clone()),
    ]);
    let mut output = CompleteMultipartUploadOutput::default();

    fill_checksums(&mut output, &checksums);

    assert_eq!(output.checksum_crc32.as_deref(), Some(checksum.encoded.as_str()));
    assert_eq!(output.checksum_type.unwrap().as_str(), "FULL_OBJECT");
    assert!(output.checksum_sha256.is_none());
}

#[tokio::test]
async fn a_signed_client_cannot_choose_the_version_of_a_new_multipart_upload() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    let (template, objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads", HeaderMap::new(), (),
        ScriptedObjects::default(),
    );
    let state = Prepared::of(&template.extensions).state;
    let request = signed_peer_request(
        state,
        SignRequest {
            method: "POST".into(),
            host: "s3.example".into(),
            path: "/records/archive".into(),
            query: vec![
                ("uploads".into(), String::new()),
                ("versionId".into(), "be465834-b96e-46d1-bbcf-b389c2f9aa63".into()),
            ],
            ..Default::default()
        },
        bytes::Bytes::new(),
    );

    let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

    let (head, body) = response.into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();
    assert_eq!(head.status, StatusCode::FORBIDDEN, "{}", String::from_utf8_lossy(&body));
    assert!(String::from_utf8_lossy(&body).contains("<Code>AccessDenied</Code>"));
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn a_raw_sse_c_replica_keeps_its_original_multipart_seal() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::cmd::{SealRequest, VALID_SSE_REPLICATION_HEADERS, new_encrypt_metadata_with};
    use s3lite_services::internal::crypto;
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    let (template, objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads", HeaderMap::new(), (),
        ScriptedObjects {
            new_upload: NewMultipartUploadResult { upload_id: UPLOAD.into(), ..Default::default() },
            ..Default::default()
        },
    );
    let state = Prepared::of(&template.extensions).state;
    state.cells.cfg.compress_config.write().enabled = true;
    let mut seal = std::collections::HashMap::new();
    new_encrypt_metadata_with(
        state.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC), key_id: "", key: &[29; 32],
            bucket: BUCKET, object: KEY, crypto_ctx: Default::default(),
        },
        &mut seal,
    ).await.unwrap();
    seal.insert(crypto::META_MULTIPART.into(), String::new());
    let mut headers: Vec<_> = VALID_SSE_REPLICATION_HEADERS.iter()
        .filter_map(|(stored, wire)| seal.get(stored).map(|value| (wire.clone(), value.clone())))
        .collect();
    headers.extend([
        (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
        (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
    ]);
    let request = signed_peer_request(state, SignRequest {
        method: "POST".into(), host: "s3.example".into(), path: "/records/archive".into(),
        query: vec![("uploads".into(), String::new())], headers,
    }, bytes::Bytes::new());

    let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let writes = objects.new_upload_options.lock();
    let [written] = writes.as_slice() else { panic!("expected one multipart upload") };
    for (name, value) in seal {
        assert_eq!(written.user_defined[&name], value);
    }
    assert!(written.replication_request);
    assert!(!written.user_defined.contains_key(&format!("{RESERVED_METADATA_PREFIX}compression")));
}

#[tokio::test]
async fn multipart_creation_saves_compression_and_full_object_checksum_requirements() {
    let (request, objects) = request(
        "CreateMultipartUpload",
        Method::POST,
        "/records/archive?uploads",
        headers(&[
            ("content-type", "text/plain"),
            ("x-amz-tagging", "class=archive"),
            ("x-amz-checksum-algorithm", "CRC32"),
            ("x-amz-checksum-type", "FULL_OBJECT"),
        ]),
        CreateMultipartUploadInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            ..Default::default()
        },
        ScriptedObjects {
            new_upload: NewMultipartUploadResult {
                upload_id: UPLOAD.into(),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    Prepared::of(&request.extensions)
        .state
        .cells
        .cfg
        .compress_config
        .write()
        .enabled = true;

    let reply = Adapter.create_multipart_upload(request).await.unwrap().output;

    assert_eq!(reply.upload_id.as_deref(), Some(UPLOAD));
    let uploads = objects.new_upload_options.lock();
    let [options] = uploads.as_slice() else {
        panic!("expected one upload")
    };
    assert_eq!(options.user_defined[xhttp::AMZ_OBJECT_TAGGING], "class=archive");
    assert_eq!(
        options.user_defined[&format!("{RESERVED_METADATA_PREFIX}compression")],
        s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2
    );
    let kind = options.want_checksum.as_ref().unwrap().type_;
    assert_eq!(kind.base().string(), "CRC32");
    assert!(kind.full_object_requested());
    assert!(kind.is(hash::CHECKSUM_MULTIPART | hash::CHECKSUM_INCLUDES_MULTIPART));
}

#[tokio::test]
async fn multipart_creation_refuses_invalid_storage_or_checksum_options() {
    for (invalid, code) in [
        (
            headers(&[("x-amz-storage-class", "INVALID_CLASS")]),
            ERR_INVALID_STORAGE_CLASS,
        ),
        (
            headers(&[
                ("x-amz-checksum-algorithm", "SHA256"),
                ("x-amz-checksum-type", "FULL_OBJECT"),
            ]),
            ERR_INVALID_CHECKSUM,
        ),
        (
            headers(&[("x-amz-checksum-algorithm", "CRC16")]),
            ERR_INVALID_CHECKSUM,
        ),
        (
            headers(&[("x-amz-checksum-type", "MULTIPART")]),
            ERR_INVALID_CHECKSUM,
        ),
    ] {
        let (request, objects) = request(
            "CreateMultipartUpload",
            Method::POST,
            "/records/archive?uploads",
            invalid,
            CreateMultipartUploadInput {
                bucket: BUCKET.into(),
                key: KEY.into(),
                ..Default::default()
            },
            ScriptedObjects::default(),
        );

        let error = Adapter.create_multipart_upload(request).await.unwrap_err();

        assert_eq!(error.code(), from_code(code).code());
        assert!(objects.asked().is_empty());
    }
}

#[tokio::test]
async fn creating_an_upload_requires_permission_to_put_the_target_object() {
    use s3lite_services::pkg::policy;

    let (request, objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads", HeaderMap::new(),
        CreateMultipartUploadInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
        ScriptedObjects::default(),
    );
    Prepared::of(&request.extensions).state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        only: Some(vec![policy::GET_OBJECT_ACTION]),
        ..Default::default()
    })));

    let error = Adapter.create_multipart_upload(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn multipart_initiation_refuses_invalid_tags_and_conflicting_encryption() {
    let (tagged, tagged_objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads",
        headers(&[("x-amz-tagging", "project=broken%00tag")]),
        CreateMultipartUploadInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
        ScriptedObjects::default(),
    );
    let (encrypted, encrypted_objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads",
        headers(&[
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256"),
            (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        ]),
        CreateMultipartUploadInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
        ScriptedObjects::default(),
    );

    let tag_error = Adapter.create_multipart_upload(tagged).await.unwrap_err();
    let encryption_error = Adapter.create_multipart_upload(encrypted).await.unwrap_err();

    assert_eq!(tag_error.code().as_str(), "InvalidTag");
    assert_eq!(encryption_error.code(), from_code(s3lite_types::reloc::api_errors::ERR_INCOMPATIBLE_ENCRYPTION_METHOD).code());
    assert!(tagged_objects.asked().is_empty());
    assert!(encrypted_objects.asked().is_empty());
}

#[tokio::test]
async fn multipart_initiation_and_completion_refuse_unreadable_object_lock_configuration() {
    use s3lite_types::reloc::api_errors::ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION;

    fn lose_lock_config<T>(request: &S3Request<T>) {
        let state = Prepared::of(&request.extensions).state;
        state.buckets.bucket_object_lock_sys.svc_set(Some(Arc::new(ScriptMetadata {
            fail: Some("the object lock configuration is unavailable".into()), ..Default::default()
        })));
    }
    let (create, create_objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads", HeaderMap::new(),
        CreateMultipartUploadInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
        ScriptedObjects::default(),
    );
    let (complete, complete_objects) = request(
        "CompleteMultipartUpload", Method::POST, "/records/archive?uploadId=upload-1",
        HeaderMap::new(), completion(&[1]), ScriptedObjects::default(),
    );
    lose_lock_config(&create);
    lose_lock_config(&complete);

    let create_error = Adapter.create_multipart_upload(create).await.unwrap_err();
    let complete_error = Adapter.complete_multipart_upload(complete).await.unwrap_err();

    let expected = from_code(ERR_INVALID_BUCKET_OBJECT_LOCK_CONFIGURATION);
    assert_eq!(create_error.code(), expected.code());
    assert_eq!(complete_error.code(), expected.code());
    assert!(create_objects.asked().is_empty());
    assert!(complete_objects.asked().is_empty());
}

#[tokio::test]
async fn a_multipart_upload_records_the_requested_storage_class() {
    let (request, objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads",
        headers(&[("x-amz-storage-class", "REDUCED_REDUNDANCY")]),
        CreateMultipartUploadInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
        ScriptedObjects {
            new_upload: NewMultipartUploadResult { upload_id: UPLOAD.into(), ..Default::default() },
            ..Default::default()
        },
    );

    let reply = Adapter.create_multipart_upload(request).await.unwrap();

    assert_eq!(reply.output.upload_id.as_deref(), Some(UPLOAD));
    assert_eq!(objects.new_upload_options.lock()[0].user_defined["x-amz-storage-class"], "REDUCED_REDUNDANCY");
}

#[tokio::test]
async fn creating_an_sse_s3_multipart_upload_fails_when_the_key_manager_is_unavailable() {
    use s3lite_types::reloc::api_errors::ERR_KMS_NOT_CONFIGURED;
    let (request, objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads",
        headers(&[("x-amz-server-side-encryption", "AES256")]),
        CreateMultipartUploadInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
        ScriptedObjects::default(),
    );

    let error = Adapter.create_multipart_upload(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_KMS_NOT_CONFIGURED).code());
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn abort_multipart_upload_is_idempotent_but_reports_storage_failures() {
    for (abort_error, absent) in [
        (
            anyhow::Error::new(InvalidUploadID {
                upload_id: UPLOAD.into(),
                ..Default::default()
            }),
            true,
        ),
        (anyhow::anyhow!("volume unavailable"), false),
    ] {
        let (request, objects) = request(
            "AbortMultipartUpload",
            Method::DELETE,
            "/records/archive?uploadId=upload-1",
            HeaderMap::new(),
            AbortMultipartUploadInput {
                bucket: BUCKET.into(),
                key: KEY.into(),
                upload_id: UPLOAD.into(),
                ..Default::default()
            },
            ScriptedObjects {
                abort_error: parking_lot::Mutex::new(Some(abort_error)),
                ..Default::default()
            },
        );

        let reply = Adapter.abort_multipart_upload(request).await;

        if absent {
            assert_eq!(reply.unwrap().status, Some(StatusCode::NO_CONTENT));
        } else {
            assert_eq!(reply.unwrap_err().code(), &S3ErrorCode::InternalError);
        }
        assert_eq!(objects.asked(), ["abort_multipart_upload upload-1"]);
    }
}

fn completion(numbers: &[i32]) -> CompleteMultipartUploadInput {
    let parts = numbers
        .iter()
        .map(|&number| CompletedPart {
            part_number: Some(number),
            e_tag: crate::convert::etag(PART_ETAG),
            ..Default::default()
        })
        .collect();
    CompleteMultipartUploadInput {
        bucket: BUCKET.into(),
        key: KEY.into(),
        upload_id: UPLOAD.into(),
        multipart_upload: Some(CompletedMultipartUpload { parts: Some(parts) }),
        ..Default::default()
    }
}

#[tokio::test]
async fn completion_validates_its_lock_and_checksum_headers_before_writing() {
    use s3lite_types::reloc::api_errors::ERR_INVALID_REQUEST;

    for (name, value, expected) in [
        ("x-amz-object-lock-mode", "GOVERNANCE", ERR_INVALID_REQUEST),
        ("x-amz-bypass-governance-retention", "true", ERR_INVALID_REQUEST),
        ("x-amz-checksum-type", "INVALID", ERR_INVALID_CHECKSUM),
    ] {
        let (request, objects) = request(
            "CompleteMultipartUpload", Method::POST, "/records/archive?uploadId=upload-1",
            headers(&[(name, value)]), completion(&[1]), ScriptedObjects::default(),
        );

        let error = Adapter.complete_multipart_upload(request).await.unwrap_err();

        assert_eq!(error.code(), from_code(expected).code());
        assert!(objects.asked().is_empty());
    }
}

#[tokio::test]
async fn multipart_creation_and_completion_require_replication_authority_for_a_replica() {
    let replica = || headers(&[(xhttp::AMZ_BUCKET_REPLICATION_STATUS, "REPLICA")]);
    let (create, create_objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads", replica(),
        CreateMultipartUploadInput { bucket: BUCKET.into(), key: KEY.into(), ..Default::default() },
        ScriptedObjects::default(),
    );
    let (complete, complete_objects) = request(
        "CompleteMultipartUpload", Method::POST, "/records/archive?uploadId=upload-1",
        replica(), completion(&[1]), ScriptedObjects::default(),
    );

    let create_error = Adapter.create_multipart_upload(create).await.unwrap_err();
    let complete_error = Adapter.complete_multipart_upload(complete).await.unwrap_err();

    assert_eq!(create_error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(complete_error.code(), &S3ErrorCode::AccessDenied);
    assert!(create_objects.asked().is_empty());
    assert!(complete_objects.asked().is_empty());
}

#[tokio::test]
async fn conditional_completion_returns_the_existing_objects_etag_and_modification_time() {
    let mtime = s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let (request, objects) = request(
        "CompleteMultipartUpload",
        Method::POST,
        "/records/archive?uploadId=upload-1",
        headers(&[("if-none-match", "*")]),
        completion(&[1]),
        ScriptedObjects {
            object: Some(ObjectInfo {
                e_tag: PART_ETAG.into(),
                mod_time: mtime,
                ..Default::default()
            }),
            ..Default::default()
        },
    );

    let error = Adapter.complete_multipart_upload(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::PreconditionFailed);
    let headers = error.headers().unwrap();
    assert_eq!(headers["etag"], format!("\"{PART_ETAG}\""));
    assert_eq!(headers["last-modified"], mtime.to_http_date());
    assert_eq!(objects.asked(), ["complete_multipart_upload upload-1 1"]);
}

#[tokio::test]
async fn an_upload_that_expires_before_completion_reports_no_such_upload() {
    let (request, objects) = request(
        "CompleteMultipartUpload",
        Method::POST,
        "/records/archive?uploadId=upload-1",
        headers(&[]),
        completion(&[1]),
        ScriptedObjects {
            complete_error: parking_lot::Mutex::new(Some(
                InvalidUploadID {
                    upload_id: UPLOAD.into(),
                    ..Default::default()
                }
                .into(),
            )),
            ..Default::default()
        },
    );

    let error = Adapter.complete_multipart_upload(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchUpload);
    assert_eq!(objects.asked(), ["complete_multipart_upload upload-1 1"]);
}

#[tokio::test]
async fn completing_an_upload_over_an_archived_object_queues_cleanup_of_the_old_copy() {
    use crate::doubles_tests::archive_cleanup_queue;
    use s3lite_services::cmd::Jentry;
    use s3lite_services::internal::bucket::lifecycle;
    use std::time::Duration;

    let mut object = ObjectInfo {
        bucket: BUCKET.into(),
        name: KEY.into(),
        ..Default::default()
    };
    object.transitioned_object.status = lifecycle::TRANSITION_COMPLETE.into();
    object.transitioned_object.tier = "COLD".into();
    object.transitioned_object.name = "archived-object".into();
    object.transitioned_object.version_id = "archive-generation".into();
    let (request, objects) = request(
        "CompleteMultipartUpload",
        Method::POST,
        "/records/archive?uploadId=upload-1",
        headers(&[]),
        completion(&[1]),
        ScriptedObjects {
            object: Some(object),
            written: ObjectInfo {
                bucket: BUCKET.into(),
                name: KEY.into(),
                e_tag: COMPLETED_ETAG.into(),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    let mut cleanup = archive_cleanup_queue(state, objects);

    let response = Adapter.complete_multipart_upload(request).await.unwrap();

    assert_eq!(response.output.e_tag.unwrap().value(), COMPLETED_ETAG);
    let job = tokio::time::timeout(Duration::from_secs(2), cleanup.recv())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let entry = job.as_any().downcast_ref::<Jentry>().unwrap();
    assert_eq!((entry.bucket.as_str(), entry.object.as_str()), (BUCKET, KEY));
    assert_eq!(entry.remote_object, "archived-object");
    assert_eq!(entry.remote_version_id, "archive-generation");
    assert_eq!(entry.tier_name, "COLD");
}

#[tokio::test]
async fn completion_accepts_ordered_nonconsecutive_parts() {
    let listing = completion(&[1, 3]);
    let parts = parts_of(&listing).unwrap();
    assert_eq!(parts.iter().map(|part| part.part_number).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(parts[0].e_tag, PART_ETAG);

    assert_eq!(multipart_etag(&parts), COMPLETED_ETAG);
    let (request, objects) = request(
        "CompleteMultipartUpload",
        Method::POST,
        "/records/archive?uploadId=upload-1",
        headers(&[("host", "s3.example")]),
        listing,
        ScriptedObjects {
            written: ObjectInfo {
                e_tag: COMPLETED_ETAG.into(),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let response = Adapter.complete_multipart_upload(request).await.unwrap().output;

    assert_eq!(response.bucket.as_deref(), Some(BUCKET));
    assert_eq!(response.key.as_deref(), Some(KEY));
    assert_eq!(response.e_tag.unwrap().value(), COMPLETED_ETAG);
    assert!(
        objects
            .asked()
            .iter()
            .any(|call| call == "complete_multipart_upload upload-1 2")
    );
}

#[tokio::test]
async fn a_replica_completion_counts_the_logical_size_of_the_completed_object() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_ctx::Ctx;
    use s3lite_services::cmd::{current_replication_stats, new_replication_stats};
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    const VERSION: &str = "954349e6-b6c1-45e3-9d07-a08286770955";
    let (template, objects) = request(
        "CompleteMultipartUpload",
        Method::POST,
        "/records/archive?uploadId=upload-1",
        HeaderMap::new(),
        (),
        ScriptedObjects {
            written: ObjectInfo {
                bucket: BUCKET.into(),
                name: KEY.into(),
                e_tag: COMPLETED_ETAG.into(),
                version_id: VERSION.into(),
                size: 640,
                actual_size: Some(4096),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let state = Prepared::of(&template.extensions).state;
    let background = Ctx::background().child();
    background.cancel();
    *state.repl.replication_stats.write() = Some(new_replication_stats(state, &background, objects.clone()));
    let xml = format!(
        "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>\"{PART_ETAG}\"</ETag></Part></CompleteMultipartUpload>"
    );
    let request = signed_peer_request(
        state,
        SignRequest {
            method: "POST".into(),
            host: "s3.example".into(),
            path: "/records/archive".into(),
            query: vec![("uploadId".into(), UPLOAD.into())],
            headers: vec![
                ("content-type".into(), "application/xml".into()),
                (xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into()),
                (xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into()),
            ],
        },
        bytes::Bytes::from(xml),
    );

    let (head, body) = crate::stack::build(state, crate::front::service(state))
        .oneshot(request)
        .await
        .unwrap()
        .into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();

    assert_eq!(head.status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(head.headers[xhttp::AMZ_VERSION_ID], VERSION);
    assert!(String::from_utf8_lossy(&body).contains("<CompleteMultipartUploadResult"));
    assert_eq!(objects.asked(), ["complete_multipart_upload upload-1 1"]);
    let stats = current_replication_stats(&state.repl).get_value(BUCKET);
    assert_eq!((stats.replica_count, stats.replica_size), (1, 4096));
}

#[tokio::test]
async fn completion_rejects_empty_repeated_or_descending_parts_before_storage() {
    for (numbers, code) in [
        (&[][..], ERR_MISSING_PART),
        (&[2, 2][..], ERR_INVALID_PART_ORDER),
        (&[3, 1][..], ERR_INVALID_PART_ORDER),
    ] {
        let (request, objects) = request(
            "CompleteMultipartUpload",
            Method::POST,
            "/records/archive?uploadId=upload-1",
            headers(&[]),
            completion(numbers),
            ScriptedObjects::default(),
        );

        assert_eq!(complete(request).await.unwrap_err().code(), from_code(code).code());
        assert!(objects.asked().is_empty());
    }
}

#[tokio::test]
async fn abort_removes_the_named_upload() {
    let (request, objects) = request(
        "AbortMultipartUpload",
        Method::DELETE,
        "/records/archive?uploadId=upload-1",
        headers(&[]),
        AbortMultipartUploadInput {
            bucket: BUCKET.into(),
            key: KEY.into(),
            upload_id: UPLOAD.into(),
            ..Default::default()
        },
        ScriptedObjects::default(),
    );

    assert_eq!(
        Adapter.abort_multipart_upload(request).await.unwrap().status,
        Some(StatusCode::NO_CONTENT)
    );
    assert_eq!(objects.asked(), ["abort_multipart_upload upload-1"]);
}

#[tokio::test]
async fn a_slow_completion_can_return_its_result_after_the_initial_response() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let (request, objects) = request(
        "CompleteMultipartUpload",
        Method::POST,
        "/records/archive?uploadId=upload-1",
        headers(&[("host", "s3.example")]),
        completion(&[1, 3]),
        ScriptedObjects {
            complete_gate: Some(gate.clone()),
            written: ObjectInfo {
                e_tag: COMPLETED_ETAG.into(),
                ..Default::default()
            },
            ..Default::default()
        },
    );

    let response = Adapter.complete_multipart_upload(request).await.unwrap().output;

    let result = response.future.expect("the upload is still completing");
    assert!(response.e_tag.is_none());
    assert_eq!(objects.asked(), ["complete_multipart_upload upload-1 2"]);
    gate.notify_one();
    let output = result.await.unwrap();
    assert_eq!(output.key.as_deref(), Some(KEY));
    assert_eq!(output.e_tag.unwrap().value(), COMPLETED_ETAG);
}

#[tokio::test]
async fn multipart_completion_with_a_tier_does_not_require_an_object_to_replace() {
    let (request, objects) = request(
        "CompleteMultipartUpload", Method::POST, "/records/archive?uploadId=upload-1",
        headers(&[("host", "s3.example")]), completion(&[1]),
        ScriptedObjects {
            written: ObjectInfo { e_tag: COMPLETED_ETAG.into(), ..Default::default() },
            ..Default::default()
        },
    );
    let state = Prepared::of(&request.extensions).state;
    let mut cleanup = crate::doubles_tests::archive_cleanup_queue(state, objects.clone());

    let response = Adapter.complete_multipart_upload(request).await.unwrap();

    assert_eq!(response.output.e_tag.unwrap().value(), COMPLETED_ETAG);
    assert_eq!(objects.asked(), ["get_object_info records archive", "complete_multipart_upload upload-1 1"]);
    assert!(matches!(cleanup.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)));
}

#[tokio::test]
async fn an_interrupted_completion_reports_internal_error_to_a_waiting_client() {
    let task = tokio::spawn(std::future::pending::<Finished>());
    task.abort();

    let error = keep_alive(task).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[tokio::test]
async fn an_interrupted_completion_can_fail_before_the_initial_response() {
    let task = tokio::spawn(std::future::pending::<Finished>());
    task.abort();

    let error = completion_response(task).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}
