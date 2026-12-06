use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptedObjects, headers, request};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::Method;
use md5::{Digest, Md5};
use s3lite_services::cmd::{
    AppState, COMP_MIN_INDEX_SIZE, ObjectInfoCompressionIndex, SealRequest, new_encrypt_metadata_with,
};
use s3lite_services::internal::kms;
use s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2;
use s3s::S3;
use s3s::dto::StreamingBlob;
use sha2::Sha256;
use std::io::{Cursor, Read};

const URI: &str = "/records/archive?partNumber=4&uploadId=upload-1";

fn input(part_number: i32, bytes: Bytes) -> UploadPartInput {
    UploadPartInput {
        bucket: "records".into(),
        key: "archive".into(),
        upload_id: "upload-1".into(),
        part_number,
        content_length: Some(bytes.len() as i64),
        body: Some(StreamingBlob::from_bytes(bytes)),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_part_uses_the_compression_chosen_when_the_upload_was_created() {
    let payload = Bytes::from("multipart data\n".repeat(1024));
    let digest = Md5::digest(&payload);
    let etag = hex::encode(digest);
    for compressed in [false, true] {
        let mut upload = MultipartInfo::default();
        if compressed {
            upload.user_defined.insert(
                format!("{RESERVED_METADATA_PREFIX}compression"),
                COMPRESSION_ALGORITHM_V2.to_owned(),
            );
        }
        let script = ScriptedObjects {
            upload,
            part: PartInfo {
                e_tag: etag.clone(),
                ..Default::default()
            },
            ..Default::default()
        };
        let (request, objects) = request(
            "UploadPart",
            ("records", "archive"),
            Method::PUT,
            URI,
            headers(&[("content-md5", &STANDARD.encode(digest))]),
            input(4, payload.clone()),
            script,
        );

        let response = Adapter.upload_part(request).await.unwrap();

        assert_eq!(response.output.e_tag.unwrap().value(), etag);
        assert_eq!(
            objects.asked(),
            ["get_multipart_info upload-1", "put_object_part upload-1 4"]
        );
        let writes = objects.part_writes.lock();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].etag, etag);
        if compressed {
            assert!(!writes[0].bytes.is_empty());
            assert!(writes[0].bytes.len() < payload.len());
            assert!(writes[0].options.index_cb.is_some());
        } else {
            assert_eq!(writes[0].bytes, payload.as_ref());
            assert!(writes[0].options.index_cb.is_none());
        }
    }
}

#[tokio::test]
async fn a_part_with_a_different_checksum_algorithm_is_rejected_before_storage() {
    let payload = Bytes::from_static(b"multipart data");
    let mut upload = MultipartInfo::default();
    upload
        .user_defined
        .insert(hash::SRV_MULTIPART_CHECKSUM.get().to_owned(), "CRC32".into());
    let (request, objects) = request(
        "UploadPart",
        ("records", "archive"),
        Method::PUT,
        URI,
        headers(&[("x-amz-checksum-sha256", &STANDARD.encode(Sha256::digest(&payload)))]),
        input(4, payload),
        ScriptedObjects {
            upload,
            ..Default::default()
        },
    );

    let error = upload_part(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InvalidArgument);
    assert_eq!(objects.asked(), ["get_multipart_info upload-1"]);
    assert!(objects.part_writes.lock().is_empty());
}

#[tokio::test]
async fn an_untrusted_part_cannot_write_to_an_upload_as_a_replica() {
    let (request, objects) = request(
        "UploadPart", ("records", "archive"), Method::PUT, URI,
        headers(&[(xhttp::AMZ_BUCKET_REPLICATION_STATUS, "REPLICA")]),
        input(4, Bytes::from_static(b"archive segment")), ScriptedObjects::default(),
    );

    let error = Adapter.upload_part(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["get_multipart_info upload-1"]);
    assert!(objects.part_writes.lock().is_empty());
}

#[tokio::test]
async fn a_part_requires_a_content_length_within_the_object_limit() {
    use s3lite_services::cmd::GLOBAL_MAX_OBJECT_SIZE;
    use s3lite_types::reloc::api_errors::{ERR_ENTITY_TOO_LARGE, ERR_MISSING_CONTENT_LENGTH};

    for (length, code) in [
        (None, ERR_MISSING_CONTENT_LENGTH),
        (Some(GLOBAL_MAX_OBJECT_SIZE + 1), ERR_ENTITY_TOO_LARGE),
    ] {
        let mut input = input(4, Bytes::new());
        input.content_length = length;
        let (request, objects) = request(
            "UploadPart",
            ("records", "archive"),
            Method::PUT,
            URI,
            HeaderMap::new(),
            input,
            ScriptedObjects::default(),
        );

        let error = Adapter.upload_part(request).await.unwrap_err();

        assert_eq!(error.code(), from_code(code).code());
        assert!(objects.asked().is_empty());
        assert!(objects.part_writes.lock().is_empty());
    }
}

#[tokio::test]
async fn a_compressed_part_rejects_bad_digests_and_an_algorithm_mismatch_before_writing() {
    use s3lite_types::reloc::api_errors::ERR_INVALID_CHECKSUM;

    let payload = Bytes::from_static(b"archived part");
    let sha256 = STANDARD.encode(Sha256::digest(&payload));
    let invalid_checksum = from_code(ERR_INVALID_CHECKSUM);
    for (name, value, code) in [
        ("x-amz-checksum-sha256", "not-base64", invalid_checksum.code().as_str()),
        ("x-amz-content-sha256", "not-hexadecimal", "XAmzContentSHA256Mismatch"),
        ("x-amz-checksum-sha256", sha256.as_str(), "InvalidArgument"),
    ] {
        let mut upload = MultipartInfo::default();
        upload.user_defined.insert(format!("{RESERVED_METADATA_PREFIX}compression"), COMPRESSION_ALGORITHM_V2.into());
        upload.user_defined.insert(hash::SRV_MULTIPART_CHECKSUM.get().into(), "CRC32".into());
        let (request, objects) = request(
            "UploadPart",
            ("records", "archive"),
            Method::PUT,
            URI,
            headers(&[(name, value)]),
            input(4, payload.clone()),
            ScriptedObjects { upload, ..Default::default() },
        );

        let error = Adapter.upload_part(request).await.unwrap_err();

        assert_eq!(error.code().as_str(), code);
        assert_eq!(objects.asked(), ["get_multipart_info upload-1"]);
        assert!(objects.part_writes.lock().is_empty());
    }
}

#[tokio::test]
async fn a_part_echoes_a_verified_checksum_and_refuses_a_checksum_mismatch() {
    let payload = Bytes::from_static(b"multipart archive data");
    let expected = STANDARD.encode(Sha256::digest(&payload));
    let stale = STANDARD.encode(Sha256::digest(b"a previous version of the part"));
    for (checksum, valid) in [(&expected, true), (&stale, false)] {
        let mut upload = MultipartInfo::default();
        upload
            .user_defined
            .insert(hash::SRV_MULTIPART_CHECKSUM.get().into(), "SHA256".into());
        let (request, objects) = request(
            "UploadPart",
            ("records", "archive"),
            Method::PUT,
            URI,
            headers(&[("x-amz-checksum-sha256", checksum)]),
            input(4, payload.clone()),
            ScriptedObjects {
                upload,
                ..Default::default()
            },
        );

        let result = Adapter.upload_part(request).await;

        assert_eq!(
            objects.asked(),
            ["get_multipart_info upload-1", "put_object_part upload-1 4"]
        );
        let writes = objects.part_writes.lock();
        if valid {
            assert_eq!(result.unwrap().headers["x-amz-checksum-sha256"], expected);
            assert_eq!(writes[0].bytes, payload.as_ref());
        } else {
            assert_eq!(result.unwrap_err().code().as_str(), "XAmzContentChecksumMismatch");
            assert!(writes.is_empty());
        }
    }
}

#[tokio::test]
async fn part_numbers_outside_the_upload_range_are_rejected_before_looking_it_up() {
    for (number, code) in [(0, ERR_INVALID_PART), (10_001, ERR_INVALID_MAX_PARTS)] {
        let uri = format!("/records/archive?partNumber={number}&uploadId=upload-1");
        let (request, objects) = request(
            "UploadPart",
            ("records", "archive"),
            Method::PUT,
            &uri,
            HeaderMap::new(),
            input(number, Bytes::new()),
            ScriptedObjects::default(),
        );

        assert_eq!(upload_part(request).await.unwrap_err().code(), from_code(code).code());
        assert!(objects.asked().is_empty());
    }
}

#[tokio::test]
async fn a_customer_encrypted_part_rejects_a_malformed_version_before_looking_up_the_upload() {
    let uri = format!("{URI}&versionId=yesterday");
    let key = [17; 32];
    let (mut request, objects) = request(
        "UploadPart",
        ("records", "archive"),
        Method::PUT,
        &uri,
        headers(&[
            ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
            ("x-amz-server-side-encryption-customer-key", &STANDARD.encode(key)),
            ("x-amz-server-side-encryption-customer-key-md5", &STANDARD.encode(Md5::digest(key))),
        ]),
        input(4, Bytes::from_static(b"archive")),
        ScriptedObjects::default(),
    );
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).secure = true;

    let error = Adapter.upload_part(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InvalidArgument);
    assert!(error.message().unwrap().contains("Invalid version id specified"));
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn an_invalid_part_content_md5_is_rejected_before_the_upload_lookup() {
    let (request, objects) = request(
        "UploadPart",
        ("records", "archive"),
        Method::PUT,
        URI,
        headers(&[("content-md5", "too-short")]),
        input(4, Bytes::from_static(b"part data")),
        ScriptedObjects::default(),
    );

    let error = Adapter.upload_part(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_INVALID_DIGEST).code());
    assert!(objects.asked().is_empty());
    assert!(objects.part_writes.lock().is_empty());
}

#[tokio::test]
async fn a_part_for_an_aborted_upload_reports_no_such_upload_without_writing_it() {
    use s3lite_types::cmd::InvalidUploadID;

    let (request, objects) = request(
        "UploadPart",
        ("records", "archive"),
        Method::PUT,
        URI,
        HeaderMap::new(),
        input(4, Bytes::from_static(b"late part")),
        ScriptedObjects {
            multipart_info_error: parking_lot::Mutex::new(Some(
                InvalidUploadID {
                    upload_id: "upload-1".into(),
                    ..Default::default()
                }
                .into(),
            )),
            ..Default::default()
        },
    );

    let error = upload_part(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::NoSuchUpload);
    assert_eq!(objects.asked(), ["get_multipart_info upload-1"]);
    assert!(objects.part_writes.lock().is_empty());
}

#[tokio::test]
async fn a_trusted_sse_c_replica_part_preserves_the_sources_ciphertext() {
    use crate::doubles_tests::signed_peer_request;
    use s3lite_services::s3_client::signer::SignRequest;
    use tower::ServiceExt as _;

    let config = Box::leak(Box::new(AppState::new()));
    let mut upload = MultipartInfo::default();
    let key = new_encrypt_metadata_with(
        config.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC),
            key_id: "",
            key: &[29; 32],
            bucket: "records",
            object: "archive",
            crypto_ctx: Default::default(),
        },
        &mut upload.user_defined,
    )
    .await
    .unwrap();
    upload
        .user_defined
        .insert(xhttp::AMZ_BUCKET_REPLICATION_STATUS.into(), "REPLICA".into());
    let payload = b"source part for the replica";
    let mut ciphertext = Vec::new();
    let mut encrypted: Box<dyn std::io::Read + Send> = sio::encrypt_reader(
        Cursor::new(payload),
        sio::Config {
            key: key.derive_part_key(4).to_vec(),
            nonce: Some(part_nonce("upload-1", 4)),
            ..Default::default()
        },
    )
    .unwrap();
    encrypted.read_to_end(&mut ciphertext).unwrap();
    let ciphertext = Bytes::from(ciphertext);
    let (template, objects) = request(
        "UploadPart",
        ("records", "archive"),
        Method::PUT,
        URI,
        HeaderMap::new(),
        (),
        ScriptedObjects {
            upload,
            part: PartInfo {
                e_tag: hex::encode(key.seal_e_tag(&Md5::digest(payload))),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    let state = Prepared::of(&template.extensions).state;
    let request = signed_peer_request(
        state,
        SignRequest {
            method: "PUT".into(),
            host: "s3.example".into(),
            path: "/records/archive".into(),
            query: vec![
                ("partNumber".into(), "4".into()),
                ("uploadId".into(), "upload-1".into()),
            ],
            headers: vec![(xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into())],
        },
        ciphertext.clone(),
    );

    let response = crate::stack::build(state, crate::front::service(state))
        .oneshot(request)
        .await
        .unwrap();
    let (head, body) = response.into_parts();
    let body = axum::body::to_bytes(body, 4096).await.unwrap();

    assert_eq!(head.status, http::StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(
        objects.asked(),
        ["get_multipart_info upload-1", "put_object_part upload-1 4"]
    );
    let writes = objects.part_writes.lock();
    assert_eq!(writes[0].bytes, ciphertext.as_ref());
    assert!(writes[0].options.replication_request);
    assert!(writes[0].options.encrypt_fn.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sse_s3_uploads_encrypt_each_part_and_seal_the_compression_index() {
    let config = Box::leak(Box::new(AppState::new()));
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("multipart-key", &[31; 32]).unwrap());
    *config.cells.cfg.kms.write() = Some(kms.clone());
    let payload = Bytes::from(vec![b'a'; COMP_MIN_INDEX_SIZE as usize + 1]);
    let digest = Md5::digest(&payload);

    for compressed in [false, true] {
        let mut upload = MultipartInfo::default();
        if compressed {
            upload.user_defined.insert(
                format!("{RESERVED_METADATA_PREFIX}compression"),
                COMPRESSION_ALGORITHM_V2.into(),
            );
        }
        let key = new_encrypt_metadata_with(
            config.host_ports(),
            SealRequest {
                kind: Some(&crypto::S3),
                key_id: "",
                key: &[],
                bucket: "records",
                object: "archive",
                crypto_ctx: Default::default(),
            },
            &mut upload.user_defined,
        )
        .await
        .unwrap();
        let sealed = hex::encode(key.seal_e_tag(&digest));
        let metadata = upload.user_defined.clone();
        let (request, objects) = request(
            "UploadPart",
            ("records", "archive"),
            Method::PUT,
            URI,
            headers(&[("content-md5", &STANDARD.encode(digest))]),
            input(4, payload.clone()),
            ScriptedObjects {
                upload,
                part: PartInfo {
                    e_tag: sealed.clone(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        let state = Prepared::of(&request.extensions).state;
        *state.cells.cfg.kms.write() = Some(kms.clone());

        let response = upload_part(request).await.unwrap();

        assert_eq!(response.headers["x-amz-server-side-encryption"], "AES256");
        assert_eq!(response.output.e_tag.unwrap().value(), hex::encode(digest));
        assert_eq!(
            objects.asked(),
            ["get_multipart_info upload-1", "put_object_part upload-1 4"]
        );
        let (bytes, index) = {
            let writes = objects.part_writes.lock();
            let [write] = writes.as_slice() else {
                panic!("expected one uploaded part")
            };
            let stored_etag = key.unseal_e_tag(&hex::decode(&write.etag).unwrap()).unwrap();
            assert_eq!(stored_etag, digest.as_slice());
            assert!(write.options.encrypt_fn.is_some());
            (
                write.bytes.clone(),
                write.options.index_cb.as_ref().map(|index| index()),
            )
        };
        let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(
            Cursor::new(bytes),
            sio::Config {
                key: key.derive_part_key(4).to_vec(),
                ..Default::default()
            },
        )
        .unwrap();
        let mut plain = Vec::new();
        reader.read_to_end(&mut plain).unwrap();
        if compressed {
            assert!(!plain.is_empty() && plain.len() < payload.len());
            let index = index.expect("a compressed part has a stored index");
            let oi = ObjectInfo {
                bucket: "records".into(),
                name: "archive".into(),
                user_defined: metadata,
                ..Default::default()
            };
            let decoded = oi
                .compression_index_decrypt(state.host_ports(), &index, &HeaderMap::new())
                .await
                .unwrap();
            assert!(!decoded.is_empty());
            assert_ne!(index, decoded);
        } else {
            assert_eq!(plain, payload.as_ref());
            assert!(index.is_none());
        }
    }
}

#[tokio::test]
async fn a_customer_encrypted_upload_accepts_only_the_original_key() {
    let config = Box::leak(Box::new(AppState::new()));
    let customer_key = [17; 32];
    let mut upload = MultipartInfo::default();
    let key = new_encrypt_metadata_with(
        config.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC),
            key_id: "",
            key: &customer_key,
            bucket: "records",
            object: "archive",
            crypto_ctx: Default::default(),
        },
        &mut upload.user_defined,
    )
    .await
    .unwrap();
    let payload = Bytes::from_static(b"part protected by a customer key");
    let etag = hex::encode(key.seal_e_tag(&Md5::digest(&payload)));
    let key_digest = STANDARD.encode(Md5::digest(customer_key));
    let key_headers = headers(&[
        ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
        (
            "x-amz-server-side-encryption-customer-key",
            &STANDARD.encode(customer_key),
        ),
        ("x-amz-server-side-encryption-customer-key-md5", &key_digest),
    ]);
    let wrong_key = [19; 32];
    let wrong_headers = headers(&[
        ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
        ("x-amz-server-side-encryption-customer-key", &STANDARD.encode(wrong_key)),
        ("x-amz-server-side-encryption-customer-key-md5", &STANDARD.encode(Md5::digest(wrong_key))),
    ]);
    for (header, expected) in [
        (HeaderMap::new(), Some(from_code(ERR_SSE_MULTIPART_ENCRYPTED).code().clone())),
        (wrong_headers, Some(s3s::S3ErrorCode::AccessDenied)),
        (key_headers, None),
    ] {
        let (request, objects) = request(
            "UploadPart",
            ("records", "archive"),
            Method::PUT,
            URI,
            header,
            input(4, payload.clone()),
            ScriptedObjects {
                upload: upload.clone(),
                part: PartInfo {
                    e_tag: etag.clone(),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        let response = upload_part(request).await;
        if let Some(error) = expected {
            assert_eq!(response.unwrap_err().code(), &error);
            assert_eq!(objects.asked(), ["get_multipart_info upload-1"]);
            assert!(objects.part_writes.lock().is_empty());
        } else {
            let response = response.unwrap();
            assert_eq!(
                response.headers["x-amz-server-side-encryption-customer-algorithm"],
                "AES256"
            );
            assert_eq!(
                response.headers["x-amz-server-side-encryption-customer-key-md5"],
                key_digest
            );
            assert!(
                !response
                    .headers
                    .contains_key("x-amz-server-side-encryption-customer-key")
            );
            assert_eq!(
                objects.asked(),
                ["get_multipart_info upload-1", "put_object_part upload-1 4"]
            );
            let writes = objects.part_writes.lock();
            let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(
                Cursor::new(writes[0].bytes.clone()),
                sio::Config {
                    key: key.derive_part_key(4).to_vec(),
                    ..Default::default()
                },
            )
            .unwrap();
            let mut plain = Vec::new();
            reader.read_to_end(&mut plain).unwrap();
            assert_eq!(plain, payload.as_ref());
        }
    }
}
