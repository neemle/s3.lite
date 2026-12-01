use super::*;
use crate::cfg_digest::RawBody;
use crate::ctx::Prepared;
use crate::doubles_tests::{
    ScriptMetadata, ScriptPolicy, ScriptedObjects, StoredObject, headers, request_with_metadata,
};
use crate::errors::from_code;
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use http::{HeaderMap, Method};
use md5::{Digest as _, Md5};
use s3lite_services::cmd::{
    BUCKET_METADATA_FILE, BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION, BucketMetadata, NoPeers,
};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{BucketInfo, ObjectInfo};
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3s::dto::CORSRule;
use s3s::{S3, S3ErrorCode};
use std::sync::Arc;

const ORIGIN: &str = "https://uploads.example.test";

fn rule(method: &str) -> CORSRule {
    CORSRule {
        allowed_methods: vec![method.into()],
        allowed_origins: vec![ORIGIN.into()],
        expose_headers: Some(vec!["ETag".into()]),
        max_age_seconds: Some(600),
        ..Default::default()
    }
}

#[test]
fn cors_validates_the_document_serialized_from_escaped_rule_text() {
    let config = CORSConfiguration {
        cors_rules: vec![CORSRule {
            id: Some("research & development".into()),
            max_age_seconds: Some(0),
            ..rule("GET")
        }],
    };

    let xml = validated(&config).unwrap();
    let stored: CORSConfiguration = from_stored_xml(&xml, &[]).unwrap();

    assert_eq!(stored.cors_rules, config.cors_rules);
}

fn request<T>(
    api: &str,
    method: Method,
    request_headers: HeaderMap,
    input: T,
    script: ScriptMetadata,
) -> (S3Request<T>, Arc<ScriptedObjects>, Arc<ScriptMetadata>) {
    let created = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let previous = BucketMetadata {
        name: "bucket".into(),
        created,
        cors_config_xml: script.cors_xml.clone().unwrap_or_default(),
        cors_config_updated_at: created,
        ..Default::default()
    };
    let header = [
        BUCKET_METADATA_FORMAT.to_le_bytes(),
        BUCKET_METADATA_VERSION.to_le_bytes(),
    ]
    .concat();
    let data = previous.encode_msg(header);
    let objects = ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        stored_object: Some(StoredObject {
            info: ObjectInfo {
                bucket: ".s3lite.sys".into(),
                name: format!("{BUCKET_META_PREFIX}/bucket/{BUCKET_METADATA_FILE}"),
                size: data.len() as i64,
                ..Default::default()
            },
            data,
        }),
        ..Default::default()
    };
    let (request, objects, script) = request_with_metadata(
        api,
        ("bucket", ""),
        method,
        "/bucket?cors",
        request_headers,
        input,
        objects,
        ScriptPolicy::default(),
        script,
    );
    Prepared::of(&request.extensions)
        .state
        .notify
        .notification_sys
        .svc_set(Some(Arc::new(NoPeers)));
    (request, objects, script)
}

fn put(
    cors_configuration: CORSConfiguration,
    length: Option<u64>,
    script: ScriptMetadata,
) -> (S3Request<PutBucketCorsInput>, Arc<ScriptedObjects>, Arc<ScriptMetadata>) {
    let xml = to_xml(&cors_configuration);
    let digest = STANDARD.encode(Md5::digest(&xml));
    let mut request_headers = headers(&[("content-md5", &digest)]);
    if let Some(length) = length {
        request_headers.insert(http::header::CONTENT_LENGTH, length.to_string().parse().unwrap());
    }
    let input = PutBucketCorsInput::builder()
        .bucket("bucket".into())
        .cors_configuration(cors_configuration)
        .build()
        .unwrap();
    let (mut request, objects, script) = request("PutBucketCors", Method::PUT, request_headers, input, script);
    request.extensions.insert(RawBody(Bytes::from(xml)));
    (request, objects, script)
}

#[tokio::test]
async fn put_saves_the_validated_cors_rules_under_the_metadata_lock() {
    let config = CORSConfiguration {
        cors_rules: vec![rule("GET")],
    };
    let length = to_xml(&config).len() as u64;
    let (request, objects, script) = put(config, Some(length), ScriptMetadata::default());

    Adapter.put_bucket_cors(request).await.unwrap();

    let saved = script.saved.lock();
    let [metadata] = saved.as_slice() else {
        panic!("expected one metadata save")
    };
    let cors = cors::parse_bucket_cors_config(metadata.cors_config_xml.as_slice()).unwrap();
    assert_eq!(cors.cors_rules[0].allowed_origins, [ORIGIN]);
    assert_eq!(cors.cors_rules[0].allowed_methods, ["GET"]);
    assert_eq!(cors.cors_rules[0].max_age_seconds, 600);
    assert!(metadata.cors_config_updated_at > metadata.created);
    assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);
}

#[tokio::test]
async fn decoded_cors_xml_must_match_its_sha256_checksum_before_saving() {
    let config = CORSConfiguration {
        cors_rules: vec![rule("GET")],
    };
    let xml = to_xml(&config);
    let other = to_xml(&CORSConfiguration { cors_rules: vec![rule("PUT")] });
    let length = xml.len().to_string();
    for (promised, valid) in [(&xml, true), (&other, false)] {
        let checksum = STANDARD.encode(sha2::Sha256::digest(promised));
        let input = PutBucketCorsInput::builder()
            .bucket("bucket".into())
            .cors_configuration(config.clone())
            .build()
            .unwrap();
        let (mut put, objects, script) = request(
            "PutBucketCors",
            Method::PUT,
            headers(&[("content-length", &length), ("x-amz-checksum-sha256", &checksum)]),
            input,
            ScriptMetadata::default(),
        );
        put.extensions.insert(RawBody(Bytes::copy_from_slice(&xml)));

        let result = Adapter.put_bucket_cors(put).await;

        if valid {
            result.unwrap();
            let saved = script.saved.lock();
            assert_eq!(saved.len(), 1);
            assert_eq!(saved[0].cors_config_xml, xml);
            assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);
        } else {
            assert_eq!(result.unwrap_err().code(), &S3ErrorCode::BadDigest);
            assert!(script.saved.lock().is_empty());
            assert!(objects.locker.calls.lock().is_empty());
        }
    }
}

#[tokio::test]
async fn put_rejects_missing_and_oversized_content_length_before_writing() {
    for (length, expected) in [
        (None, ERR_MISSING_CONTENT_LENGTH),
        (Some(MAX_BUCKET_CORS_SIZE as u64 + 1), ERR_ENTITY_TOO_LARGE),
    ] {
        let config = CORSConfiguration {
            cors_rules: vec![rule("GET")],
        };
        let (request, objects, script) = put(config, length, ScriptMetadata::default());

        assert_eq!(
            Adapter.put_bucket_cors(request).await.unwrap_err().code(),
            from_code(expected).code()
        );
        assert!(objects.locker.calls.lock().is_empty());
        assert!(script.saved.lock().is_empty());
    }
}

#[tokio::test]
async fn put_refuses_an_unsupported_method_before_locking_the_metadata() {
    let config = CORSConfiguration {
        cors_rules: vec![rule("FETCH")],
    };
    let length = to_xml(&config).len() as u64;
    let (request, objects, script) = put(config, Some(length), ScriptMetadata::default());

    let error = Adapter.put_bucket_cors(request).await.unwrap_err();
    assert_eq!(error.code(), &S3ErrorCode::MalformedXML);
    assert!(error.message().unwrap().contains("unsupported method"));
    assert!(objects.locker.calls.lock().is_empty());
    assert!(script.saved.lock().is_empty());
}

#[tokio::test]
async fn get_distinguishes_missing_cors_from_a_metadata_read_failure() {
    let input = || GetBucketCorsInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let (get, _, _) = request(
        "GetBucketCors",
        Method::GET,
        headers(&[]),
        input(),
        ScriptMetadata::default(),
    );
    assert_eq!(
        Adapter.get_bucket_cors(get).await.unwrap_err().code(),
        from_code(ERR_NO_SUCH_CORS_CONFIGURATION).code()
    );

    let script = ScriptMetadata {
        fail: Some("metadata volume unavailable".into()),
        ..Default::default()
    };
    let (get, _, _) = request("GetBucketCors", Method::GET, headers(&[]), input(), script);
    assert_eq!(
        Adapter.get_bucket_cors(get).await.unwrap_err().code(),
        &S3ErrorCode::InternalError
    );
}

#[tokio::test]
async fn get_returns_stored_cors_and_delete_clears_it() {
    let expected = CORSConfiguration {
        cors_rules: vec![rule("PUT")],
    };
    let existing = || ScriptMetadata {
        cors_xml: Some(to_xml(&expected)),
        ..Default::default()
    };
    let input = GetBucketCorsInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let (get, _, _) = request("GetBucketCors", Method::GET, headers(&[]), input, existing());
    let output = Adapter.get_bucket_cors(get).await.unwrap().output;
    assert_eq!(output.cors_rules, Some(expected.cors_rules.clone()));

    let input = DeleteBucketCorsInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let (delete, objects, script) = request("DeleteBucketCors", Method::DELETE, headers(&[]), input, existing());
    Adapter.delete_bucket_cors(delete).await.unwrap();

    let saved = script.saved.lock();
    let [metadata] = saved.as_slice() else {
        panic!("expected one metadata save")
    };
    assert!(metadata.cors_config_xml.is_empty());
    assert!(metadata.cors_config_updated_at > metadata.created);
    assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);
}

#[tokio::test]
async fn cors_writes_release_the_metadata_lock_when_saving_fails() {
    let unavailable = || ScriptMetadata {
        write_fail: Some("metadata volume unavailable".into()),
        ..Default::default()
    };
    let config = CORSConfiguration {
        cors_rules: vec![rule("GET")],
    };
    let length = to_xml(&config).len() as u64;
    let (put, objects, script) = put(config, Some(length), unavailable());
    assert_eq!(
        Adapter.put_bucket_cors(put).await.unwrap_err().code(),
        &S3ErrorCode::InternalError
    );
    assert!(script.saved.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);

    let input = DeleteBucketCorsInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let (delete, objects, script) = request("DeleteBucketCors", Method::DELETE, headers(&[]), input, unavailable());
    assert_eq!(
        Adapter.delete_bucket_cors(delete).await.unwrap_err().code(),
        &S3ErrorCode::InternalError
    );
    assert!(script.saved.lock().is_empty());
    assert_eq!(*objects.locker.calls.lock(), ["get_lock", "unlock_exclusive"]);
}
