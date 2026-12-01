use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::errors::from_code;
use crate::s3::Adapter;
use http::Method;
use s3lite_services::admin_types;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::api_errors::ERR_KMS_KEY_NOT_FOUND_EXCEPTION;
use s3s::dto::{ServerSideEncryption, ServerSideEncryptionByDefault, ServerSideEncryptionRule};
use s3s::{S3, S3ErrorCode};
use std::collections::HashMap;
use std::sync::Arc;

const KEY: &str = "bucket-key";

#[test]
fn bucket_encryption_validation_maps_an_unusable_kms_id_to_malformed_xml() {
    let error = parsed(&document("aws:kms", Some("arn:aws:kms:"))).unwrap_err();
    assert_eq!(error.code(), &S3ErrorCode::MalformedXML);
    assert!(error.message().is_some_and(|message| message.contains("MasterKeyID contains unsupported characters")));
    assert_eq!(parsed(&document("aws:kms", Some("arn:aws:kms:archive-key"))).unwrap().key_id(), "archive-key");
}

fn document(algorithm: &'static str, key: Option<&str>) -> ServerSideEncryptionConfiguration {
    ServerSideEncryptionConfiguration {
        rules: vec![ServerSideEncryptionRule {
            apply_server_side_encryption_by_default: Some(ServerSideEncryptionByDefault {
                sse_algorithm: ServerSideEncryption::from_static(algorithm),
                kms_master_key_id: key.map(str::to_owned),
            }),
            ..Default::default()
        }],
    }
}

fn request<T>(api: &str, method: Method, input: T, metadata: ScriptMetadata) -> (S3Request<T>, Arc<ScriptMetadata>) {
    let objects = ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    let (request, _, metadata) = request_with_metadata(
        api,
        ("bucket", ""),
        method,
        "/bucket?encryption",
        headers(&[]),
        input,
        objects,
        ScriptPolicy::default(),
        metadata,
    );
    (request, metadata)
}

fn put(
    config: ServerSideEncryptionConfiguration,
    connection: Option<KeyProbe>,
    metadata: ScriptMetadata,
) -> (S3Request<PutBucketEncryptionInput>, Arc<ScriptMetadata>) {
    let input = PutBucketEncryptionInput::builder()
        .bucket("bucket".into())
        .server_side_encryption_configuration(config)
        .build()
        .unwrap();
    let (request, metadata) = request("PutBucketEncryption", Method::PUT, input, metadata);
    if let Some(connection) = connection {
        let mut kms = kms::new_builtin(KEY, &[1; 32]).unwrap();
        kms.conn = Box::new(connection);
        Prepared::of(&request.extensions)
            .state
            .cells
            .cfg
            .kms
            .svc_set(Some(Arc::from(kms)));
    }
    (request, metadata)
}

#[derive(Clone, Copy)]
enum ProbeResult {
    Found,
    Missing,
    Unavailable,
}

struct KeyProbe {
    result: ProbeResult,
    names: Arc<parking_lot::Mutex<Vec<String>>>,
}

#[async_trait::async_trait]
impl kms::Kms for KeyProbe {
    async fn generate_key(&self, request: &kms::GenerateKeyRequest) -> anyhow::Result<kms::DEK> {
        self.names.lock().push(request.name.clone());
        match self.result {
            ProbeResult::Found => Ok(kms::DEK {
                key_id: request.name.clone(),
                ..Default::default()
            }),
            ProbeResult::Missing => Err(kms::ERR_KEY_NOT_FOUND.into()),
            ProbeResult::Unavailable => Err(anyhow::anyhow!("key service unavailable")),
        }
    }

    async fn version(&self) -> anyhow::Result<String> {
        unreachable!()
    }
    async fn ap_is(&self) -> anyhow::Result<Vec<admin_types::KMSAPI>> {
        unreachable!()
    }
    async fn status(&self) -> anyhow::Result<HashMap<String, admin_types::ItemState>> {
        unreachable!()
    }
    async fn create_key(&self, _: &kms::CreateKeyRequest) -> anyhow::Result<()> {
        unreachable!()
    }
    async fn list_keys(&self, _: &kms::ListRequest) -> anyhow::Result<(Vec<admin_types::KMSKeyInfo>, String)> {
        unreachable!()
    }
    async fn decrypt(&self, _: &kms::DecryptRequest) -> anyhow::Result<Vec<u8>> {
        unreachable!()
    }
    async fn mac(&self, _: &kms::MACRequest) -> anyhow::Result<Vec<u8>> {
        unreachable!()
    }
}

#[tokio::test]
async fn put_checks_the_named_kms_key_and_stores_the_configuration() {
    let names = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let probe = KeyProbe {
        names: names.clone(),
        result: ProbeResult::Found,
    };
    let (request, metadata) = put(document("aws:kms", Some(KEY)), Some(probe), ScriptMetadata::default());

    Adapter.put_bucket_encryption(request).await.unwrap();

    assert_eq!(*names.lock(), [KEY]);
    let written = metadata.written.lock();
    let [(bucket, file, xml)] = written.as_slice() else {
        panic!("expected one metadata write")
    };
    assert_eq!((bucket.as_str(), file.as_str()), ("bucket", BUCKET_SSE_CONFIG));
    let stored = validate_bucket_sse_config(&mut xml.as_slice()).unwrap();
    assert_eq!(stored.algo().string(), "aws:kms");
    assert_eq!(stored.key_id(), KEY);
}

#[tokio::test]
async fn put_with_aes256_uses_no_named_key() {
    let names = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let probe = KeyProbe {
        names: names.clone(),
        result: ProbeResult::Unavailable,
    };
    let (request, metadata) = put(document("AES256", None), Some(probe), ScriptMetadata::default());
    Adapter.put_bucket_encryption(request).await.unwrap();

    assert!(names.lock().is_empty());
    let written = metadata.written.lock();
    let [(_, file, xml)] = written.as_slice() else {
        panic!("expected one metadata write")
    };
    assert_eq!(file, BUCKET_SSE_CONFIG);
    assert_eq!(
        validate_bucket_sse_config(&mut xml.as_slice()).unwrap().algo().string(),
        "AES256"
    );
}

#[tokio::test]
async fn put_reports_missing_keys_separately_from_unavailable_kms() {
    for (result, expected) in [
        (
            ProbeResult::Missing,
            from_code(ERR_KMS_KEY_NOT_FOUND_EXCEPTION).code().clone(),
        ),
        (ProbeResult::Unavailable, S3ErrorCode::InternalError),
    ] {
        let names = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let probe = KeyProbe {
            names: names.clone(),
            result,
        };
        let (request, metadata) = put(document("aws:kms", Some(KEY)), Some(probe), ScriptMetadata::default());

        assert_eq!(
            Adapter.put_bucket_encryption(request).await.unwrap_err().code(),
            &expected
        );
        assert_eq!(*names.lock(), [KEY]);
        assert!(metadata.written.lock().is_empty());
    }
}

#[tokio::test]
async fn put_rejects_an_invalid_document_or_a_server_without_kms() {
    let (invalid, metadata) = put(document("AES256", Some(KEY)), None, ScriptMetadata::default());
    assert_eq!(
        Adapter.put_bucket_encryption(invalid).await.unwrap_err().code(),
        &S3ErrorCode::MalformedXML
    );
    assert!(metadata.calls.lock().is_empty());

    let (no_kms, metadata) = put(document("aws:kms", Some(KEY)), None, ScriptMetadata::default());
    assert_eq!(
        Adapter.put_bucket_encryption(no_kms).await.unwrap_err().code(),
        from_code(ERR_KMS_NOT_CONFIGURED).code()
    );
    assert!(metadata.calls.lock().is_empty());
}

#[tokio::test]
async fn get_returns_stored_encryption_and_delete_removes_it() {
    let expected = document("aws:kms", Some(KEY));
    let metadata = ScriptMetadata {
        sse: Some(parsed(&expected).unwrap()),
        ..Default::default()
    };
    let input = GetBucketEncryptionInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let (get, _) = request("GetBucketEncryption", Method::GET, input, metadata);

    let config = Adapter
        .get_bucket_encryption(get)
        .await
        .unwrap()
        .output
        .server_side_encryption_configuration;
    assert_eq!(config.as_ref(), Some(&expected));

    let input = DeleteBucketEncryptionInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let (delete, metadata) = request(
        "DeleteBucketEncryption",
        Method::DELETE,
        input,
        ScriptMetadata::default(),
    );
    Adapter.delete_bucket_encryption(delete).await.unwrap();
    assert_eq!(
        *metadata.written.lock(),
        [("bucket".to_owned(), BUCKET_SSE_CONFIG.to_owned(), Vec::new())]
    );
}

#[tokio::test]
async fn encryption_operations_report_a_metadata_store_failure() {
    let (put, metadata) = put(
        document("AES256", None),
        Some(KeyProbe {
            names: Default::default(),
            result: ProbeResult::Unavailable,
        }),
        ScriptMetadata {
            write_fail: Some("metadata volume unavailable".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        Adapter.put_bucket_encryption(put).await.unwrap_err().code(),
        &S3ErrorCode::InternalError
    );
    assert!(metadata.written.lock().is_empty());

    let unavailable = || ScriptMetadata {
        fail: Some("metadata volume unavailable".into()),
        ..Default::default()
    };
    let input = GetBucketEncryptionInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let (get, _) = request("GetBucketEncryption", Method::GET, input, unavailable());
    assert_eq!(
        Adapter.get_bucket_encryption(get).await.unwrap_err().code(),
        &S3ErrorCode::InternalError
    );

    let input = DeleteBucketEncryptionInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let (delete, metadata) = request("DeleteBucketEncryption", Method::DELETE, input, unavailable());
    assert_eq!(
        Adapter.delete_bucket_encryption(delete).await.unwrap_err().code(),
        &S3ErrorCode::InternalError
    );
    assert!(metadata.written.lock().is_empty());
}
