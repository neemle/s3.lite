use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use http::{HeaderMap, Method};
use md5::{Digest as _, Md5};
use s3lite_services::cmd::new_bucket_sse_config_sys;
use s3lite_services::internal::{http as xhttp, kms};
use s3lite_types::cmd::NewMultipartUploadResult;
use s3s::S3;
use s3s::dto::CreateMultipartUploadInput;
use std::sync::Arc;

async fn create_encrypted_upload(headers: HeaderMap) -> HeaderMap {
    let input = CreateMultipartUploadInput {
        bucket: "records".into(),
        key: "archive".into(),
        ..Default::default()
    };
    let (mut request, objects, _) = request_with_metadata(
        "CreateMultipartUpload",
        ("records", "archive"),
        Method::POST,
        "/records/archive?uploads",
        headers,
        input,
        ScriptedObjects {
            new_upload: NewMultipartUploadResult {
                upload_id: "upload-1".into(),
                ..Default::default()
            },
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            object_lock_retention: Some(Default::default()),
            ..Default::default()
        },
    );
    let prepared = request.extensions.get_mut::<Prepared>().unwrap();
    Arc::make_mut(&mut prepared.head).secure = true;
    let state = prepared.state;
    let config = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    *state.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*config));
    *state.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("archive-key", &[41; 32]).unwrap()));

    let response = Adapter.create_multipart_upload(request).await.unwrap();

    assert_eq!(response.output.upload_id.as_deref(), Some("upload-1"));
    assert_eq!(objects.asked(), ["new_multipart_upload records archive"]);
    response.headers
}

#[tokio::test]
async fn create_multipart_upload_confirms_managed_encryption() {
    let s3 = create_encrypted_upload(headers(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "AES256")])).await;
    assert_eq!(s3[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], "AES256");
    assert!(!s3.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID));

    let context = STANDARD.encode(br#"{"category":"archived"}"#);
    let kms = create_encrypted_upload(headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION, "aws:kms"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, "archive-key"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT, &context),
    ]))
    .await;
    assert_eq!(kms[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], "aws:kms");
    assert_eq!(kms[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID], "arn:aws:kms:archive-key");
    assert_eq!(kms[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_CONTEXT], context);
}

#[tokio::test]
async fn create_multipart_upload_confirms_the_customer_algorithm_and_key_digest() {
    let key = [39; 32];
    let encoded_key = STANDARD.encode(key);
    let digest = STANDARD.encode(Md5::digest(key));
    let output = create_encrypted_upload(headers(&[
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM, "AES256"),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY, &encoded_key),
        (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5, &digest),
    ]))
    .await;

    assert_eq!(output[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM], "AES256");
    assert_eq!(output[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY_MD5], digest);
    assert!(!output.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY));
}
