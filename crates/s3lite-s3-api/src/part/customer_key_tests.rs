use super::*;
use crate::copy_part::Span;
use crate::copy_part_pipe::Stage;
use crate::copy_src::SourceReader;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptedObjects, StoredObject, headers, request};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::Method;
use md5::{Digest, Md5};
use s3lite_services::cmd::{AppState, SealRequest, new_encrypt_metadata_with};
use s3lite_services::internal::kms;
use s3lite_types::reloc::api_errors::ERR_INCOMPATIBLE_ENCRYPTION_METHOD;
use s3lite_types::reloc::readers::GetObjectReader;
use s3s::dto::{CopySource, StreamingBlob, UploadPartCopyInput};
use std::io::Cursor;

const BUCKET: &str = "records";
const OBJECT: &str = "archive";
const UPLOAD: &str = "upload-1";
const PAYLOAD: &[u8] = b"content of one part";
const CUSTOMER_KEY: [u8; 32] = [17; 32];

fn customer_headers() -> HeaderMap {
    headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &STANDARD.encode(CUSTOMER_KEY)),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &STANDARD.encode(Md5::digest(CUSTOMER_KEY))),
    ])
}

async fn upload_with_customer_key() -> MultipartInfo {
    let state = AppState::new();
    let mut upload = MultipartInfo::default();
    new_encrypt_metadata_with(
        state.host_ports(),
        SealRequest {
            kind: Some(&crypto::SSEC), key_id: "", key: &CUSTOMER_KEY,
            bucket: BUCKET, object: OBJECT, crypto_ctx: Default::default(),
        },
        &mut upload.user_defined,
    ).await.unwrap();
    upload
}

fn incompatible_encryption_headers() -> HeaderMap {
    let mut headers = customer_headers();
    headers.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, http::HeaderValue::from_static("AES256"));
    headers
}

#[tokio::test]
async fn upload_part_rejects_conflicting_encryption_headers() {
    let input = UploadPartInput {
        bucket: BUCKET.into(), key: OBJECT.into(), upload_id: UPLOAD.into(), part_number: 1,
        content_length: Some(PAYLOAD.len() as i64),
        body: Some(StreamingBlob::from_bytes(Bytes::from_static(PAYLOAD))),
        ..Default::default()
    };
    let (mut request, objects) = request(
        "UploadPart", (BUCKET, OBJECT), Method::PUT, "/records/archive?partNumber=1&uploadId=upload-1",
        incompatible_encryption_headers(), input,
        ScriptedObjects { upload: upload_with_customer_key().await, ..Default::default() },
    );
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).secure = true;

    let error = upload_part(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_INCOMPATIBLE_ENCRYPTION_METHOD).code());
    assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));
    assert!(objects.part_writes.lock().is_empty());
}

#[tokio::test]
async fn upload_part_copy_rejects_conflicting_encryption_headers() {
    let input = UploadPartCopyInput::builder()
        .bucket(BUCKET.into()).key(OBJECT.into()).upload_id(UPLOAD.into()).part_number(1)
        .copy_source(CopySource::Bucket { bucket: BUCKET.into(), key: "source".into(), version_id: None })
        .build().unwrap();
    let mut headers = incompatible_encryption_headers();
    headers.insert(xhttp::AMZ_COPY_SOURCE, http::HeaderValue::from_static("/records/source"));
    let (mut request, objects) = request(
        "UploadPartCopy", (BUCKET, OBJECT), Method::PUT, "/records/archive?partNumber=1&uploadId=upload-1",
        headers, input,
        ScriptedObjects {
            upload: upload_with_customer_key().await,
            stored_object: Some(StoredObject {
                info: ObjectInfo { bucket: BUCKET.into(), name: "source".into(), size: PAYLOAD.len() as i64, ..Default::default() },
                data: PAYLOAD.to_vec(),
            }),
            ..Default::default()
        },
    );
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).secure = true;

    let error = crate::copy_part::upload_part_copy(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_INCOMPATIBLE_ENCRYPTION_METHOD).code());
    assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));
    assert!(objects.copied_parts.lock().is_empty());
}

async fn upload_metadata(state: &AppState, kind: Option<&'static dyn crypto::Type>) -> MultipartInfo {
    let mut upload = MultipartInfo::default();
    if let Some(kind) = kind {
        new_encrypt_metadata_with(
            state.host_ports(),
            SealRequest {
                kind: Some(kind), key_id: "archive-key", key: &[], bucket: BUCKET, object: OBJECT,
                crypto_ctx: Default::default(),
            },
            &mut upload.user_defined,
        ).await.unwrap();
    }
    upload
}

fn allow_tls_and_install_kms<T>(request: &mut S3Request<T>, kms: &Arc<kms::KMS>) {
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).secure = true;
    *prepared.state.cells.cfg.kms.write() = Some(kms.clone());
}

#[tokio::test]
async fn upload_part_cannot_choose_a_version_for_a_managed_encrypted_upload() {
    let config = AppState::new();
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("archive-key", &[29; 32]).unwrap());
    *config.cells.cfg.kms.write() = Some(kms.clone());
    let upload = upload_metadata(&config, Some(&crypto::S3)).await;
    let input = UploadPartInput {
        bucket: BUCKET.into(), key: OBJECT.into(), upload_id: UPLOAD.into(), part_number: 1,
        content_length: Some(PAYLOAD.len() as i64),
        body: Some(StreamingBlob::from_bytes(Bytes::from_static(PAYLOAD))),
        ..Default::default()
    };
    let (mut request, objects) = request(
        "UploadPart", (BUCKET, OBJECT), Method::PUT,
        "/records/archive?partNumber=1&uploadId=upload-1&versionId=be465834-b96e-46d1-bbcf-b389c2f9aa63",
        HeaderMap::new(), input, ScriptedObjects { upload, ..Default::default() },
    );
    allow_tls_and_install_kms(&mut request, &kms);

    let error = upload_part(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AccessDenied);
    assert_eq!(objects.asked(), ["get_multipart_info upload-1"]);
}

#[tokio::test]
async fn upload_part_refuses_a_customer_key_when_the_upload_does_not_use_sse_c() {
    let config = AppState::new();
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("archive-key", &[29; 32]).unwrap());
    *config.cells.cfg.kms.write() = Some(kms.clone());
    for mode in [Some(&crypto::S3KMS as &dyn crypto::Type), Some(&crypto::S3), None] {
        let upload = upload_metadata(&config, mode).await;
        let input = UploadPartInput {
            bucket: BUCKET.into(), key: OBJECT.into(), upload_id: UPLOAD.into(), part_number: 1,
            content_length: Some(PAYLOAD.len() as i64), body: Some(StreamingBlob::from_bytes(Bytes::from_static(PAYLOAD))),
            ..Default::default()
        };
        let (mut request, objects) = request(
            "UploadPart", (BUCKET, OBJECT), Method::PUT, "/records/archive?partNumber=1&uploadId=upload-1",
            customer_headers(), input, ScriptedObjects { upload, ..Default::default() },
        );
        allow_tls_and_install_kms(&mut request, &kms);

        let failure = upload_part(request).await.unwrap_err();

        assert_eq!(failure.code(), from_code(ERR_SSE_MULTIPART_ENCRYPTED).code());
        assert_eq!(objects.asked(), ["get_multipart_info upload-1"]);
    }
}

#[tokio::test]
async fn copy_part_refuses_a_customer_key_when_the_upload_does_not_use_sse_c() {
    let kms: Arc<kms::KMS> = Arc::from(kms::new_builtin("archive-key", &[29; 32]).unwrap());
    let (mut request, _) = request(
        "UploadPartCopy", (BUCKET, OBJECT), Method::PUT, "/records/archive?partNumber=1&uploadId=upload-1",
        customer_headers(), (), ScriptedObjects::default(),
    );
    allow_tls_and_install_kms(&mut request, &kms);
    let state = Prepared::of(&request.extensions).state;
    let writer = Write::open(&request, BUCKET, OBJECT);

    for mode in [Some(&crypto::S3KMS as &dyn crypto::Type), None] {
        let upload = upload_metadata(state, mode).await;
        let source = SourceReader::new(GetObjectReader {
            obj_info: ObjectInfo { size: PAYLOAD.len() as i64, ..Default::default() },
            reader: Box::new(Cursor::new(PAYLOAD)), clean_up_fns: Vec::new(), once: std::sync::Once::new(),
        });
        let span = Span { offset: 0, length: PAYLOAD.len() as i64 };
        let mut stage = Stage::build(&writer, &source, &span, &upload).unwrap();

        let failure = stage.encrypt(&writer, (UPLOAD, 1), &upload, &mut ObjectOptions::default()).await.unwrap_err();

        assert_eq!(failure.code(), from_code(ERR_SSE_MULTIPART_ENCRYPTED).code());
    }
}
