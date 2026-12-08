use super::*;
use crate::call::SharedCall;
use crate::doubles_tests::{
    ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier,
};
use crate::s3::Adapter;
use axum::body::Body;
use bytes::Bytes;
use http::Method;
use md5::{Digest, Md5};
use s3lite_services::cmd::{AuthCtx, new_bucket_sse_config_sys, new_iam_handle, new_tier_config_mgr};
use s3lite_services::internal::{auth, event, http as xhttp};
use s3lite_types::cmd::ObjectInfo;
use s3s::S3;
use s3s::dto::StreamingBlob;
use std::collections::HashMap;

const URI: &str = "/records";
const BYTES: &[u8] = b"browser upload";

#[test]
fn a_form_field_used_as_a_header_must_have_a_valid_header_value() {
    let fields = BTreeMap::from([("content-type".to_string(), "text/plain\napplication/xml".to_string())]);
    let mut headers = HeaderMap::new();

    let error = form_headers(&mut headers, &fields).unwrap_err();

    assert_eq!(error.code(), malformed().code());
    assert!(!headers.contains_key(http::header::CONTENT_TYPE));
}

fn form(captured: &[(&str, &str)]) -> (S3Request<PostObjectInput>, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let credentials = auth::create_credentials("fixture-root", "fixture-secret").unwrap();
    let input = PostObjectInput {
        bucket: "records".into(),
        key: "/document".into(),
        body: Some(StreamingBlob::from_bytes(Bytes::from_static(BYTES))),
        content_length: Some(BYTES.len() as i64),
        content_type: Some("application/octet-stream".into()),
        ..Default::default()
    };
    let (mut request, objects, _, notifier) = request_with_notifier(
        "PostPolicyBucket",
        ("records", "document"),
        Method::POST,
        URI,
        headers(&[
            ("host", "s3.example"),
            ("content-type", "multipart/form-data; boundary=form"),
        ]),
        input,
        ScriptedObjects {
            written: ObjectInfo {
                bucket: "records".into(),
                name: "document".into(),
                e_tag: hex::encode(Md5::digest(BYTES)),
                ..Default::default()
            },
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            object_lock_retention: Some(Default::default()),
            ..Default::default()
        },
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    request.credentials = Some(s3s::auth::Credentials {
        access_key: credentials.access_key.clone(),
        secret_key: credentials.secret_key.as_str().into(),
    });
    *state.iam.active_cred.write() = credentials;
    *state.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(state)));
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    *state.buckets.bucket_sse_config_sys.write() = Some(Arc::new(*encryption));
    *state.tiers.tier_config_mgr.write() = Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports())));
    let incoming = http::Request::post(URI).body(Body::empty()).unwrap();
    request
        .extensions
        .insert(SharedCall::new(Call::begin(state, &incoming)));
    let names = captured
        .iter()
        .map(|&(name, value)| (name.to_string(), value.to_string()))
        .collect::<HashMap<_, _>>();
    request.extensions.insert(FormFields(names));
    (request, objects, notifier)
}

#[tokio::test]
async fn a_signed_form_writes_the_captured_tags_and_metadata_and_announces_a_post() {
    let (request, objects, notifier) = form(&[
        ("content-type", "text/plain"),
        ("x-amz-meta-owner", "archive"),
        (
            "tagging",
            "<Tagging><TagSet><Tag><Key>area</Key><Value>records</Value></Tag></TagSet></Tagging>",
        ),
    ]);

    let response = Adapter.post_object(request).await.unwrap();

    assert_eq!(
        response.headers[http::header::LOCATION],
        "http://s3.example/records/document"
    );
    let quoted_etag = format!("\"{}\"", hex::encode(Md5::digest(BYTES)));
    assert_eq!(response.output.e_tag.unwrap().value(), quoted_etag);
    assert_eq!(objects.asked(), ["put_object document"]);
    let writes = objects.put_writes.lock();
    assert_eq!(writes[0].bytes, BYTES);
    let metadata = &writes[0].options.user_defined;
    assert_eq!(metadata["content-type"], "text/plain");
    assert_eq!(metadata["X-Amz-Meta-Owner"], "archive");
    assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], "area=records");
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_POST)]
    );
}

#[tokio::test]
async fn a_browser_upload_uses_its_storage_class_and_server_side_encryption_fields() {
    use s3lite_services::cmd::decrypt_object_meta_with;
    use s3lite_services::internal::kms;
    use s3lite_services::sio;
    use s3s::dto::{ServerSideEncryption, StorageClass};
    use std::io::{Cursor, Read};

    let (mut request, objects, _) = form(&[]);
    request.input.storage_class = Some(StorageClass::from_static("REDUCED_REDUNDANCY"));
    request.input.server_side_encryption = Some(ServerSideEncryption::from_static("AES256"));
    let state = Prepared::of(&request.extensions).state;
    *state.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("archive-key", &[29; 32]).unwrap()));

    let response = Adapter.post_object(request).await.unwrap();

    assert_eq!(response.headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], "AES256");
    let (encrypted, metadata) = {
        let writes = objects.put_writes.lock();
        let [write] = writes.as_slice() else { panic!("expected one stored object") };
        assert_eq!(write.options.user_defined[xhttp::AMZ_STORAGE_CLASS], "REDUCED_REDUNDANCY");
        (write.bytes.clone(), write.options.user_defined.clone())
    };
    let key = decrypt_object_meta_with(state.host_ports(), &[], "records", "document", &metadata).await.unwrap();
    let mut reader: Box<dyn Read + Send> = sio::decrypt_reader(Cursor::new(encrypted), sio::Config { key, ..Default::default() }).unwrap();
    let mut plaintext = Vec::new();
    reader.read_to_end(&mut plaintext).unwrap();
    assert_eq!(plaintext, BYTES);
}

#[tokio::test]
async fn a_signed_browser_post_accepts_multiline_tagging() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;
    use s3lite_time::Timestamp;
    use std::time::Duration;
    use tower::ServiceExt as _;

    let (template, objects, notifier) = form(&[]);
    let state = Prepared::of(&template.extensions).state;
    state.cells.cfg.site.write().region = "us-east-1".into();
    let credentials = state.iam.active_cred.read().clone();
    let now = Timestamp::now();
    let utc = now.to_rfc3339_nano();
    let day = utc[..10].replace('-', "");
    let time = format!("{day}T{}Z", utc[11..19].replace(':', ""));
    let expiry = (now + Duration::from_secs(600)).to_rfc3339_nano();
    let scope = format!("{}/{day}/us-east-1/s3/aws4_request", credentials.access_key);
    let policy = STANDARD.encode(format!(
        r#"{{"expiration":"{expiry}","conditions":[{{"bucket":"records"}},{{"key":"document"}},
        {{"x-amz-algorithm":"AWS4-HMAC-SHA256"}},{{"x-amz-credential":"{scope}"}},{{"x-amz-date":"{time}"}},
        ["starts-with","$tagging","<Tagging>"]]}}"#
    ));
    let sign = |key: &[u8], value: &str| {
        let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
        mac.update(value.as_bytes());
        mac.finalize().into_bytes().to_vec()
    };
    let mut key = format!("AWS4{}", credentials.secret_key).into_bytes();
    for value in [day.as_str(), "us-east-1", "s3", "aws4_request"] {
        key = sign(&key, value);
    }
    let signature = hex::encode(sign(&key, &policy));
    let tags = "<Tagging>\r\n  <TagSet><Tag><Key>area</Key><Value>records</Value></Tag></TagSet>\r\n</Tagging>";
    let mut multipart = String::new();
    for (name, value) in [
        ("key", "document"), ("tagging", tags), ("x-amz-algorithm", "AWS4-HMAC-SHA256"),
        ("x-amz-credential", scope.as_str()), ("x-amz-date", time.as_str()),
        ("policy", policy.as_str()), ("x-amz-signature", signature.as_str()),
    ] {
        multipart.push_str(&format!("--form\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"));
    }
    multipart.push_str("--form\r\nContent-Disposition: form-data; name=\"file\"; filename=\"archive.txt\"\r\nContent-Type: text/plain\r\n\r\nbrowser upload\r\n--form--\r\n");
    let request = http::Request::post(URI).header("host", "s3.example")
        .header("content-type", "multipart/form-data; boundary=form")
        .header("content-length", multipart.len()).body(Body::from(multipart)).unwrap();

    let response = crate::stack::build(state, crate::front::service(state)).oneshot(request).await.unwrap();

    let status = response.status();
    let document = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert_eq!(status, http::StatusCode::NO_CONTENT, "{}", String::from_utf8_lossy(&document));
    let writes = objects.put_writes.lock();
    let [write] = writes.as_slice() else { panic!("expected one stored object") };
    assert_eq!(write.bytes, BYTES);
    assert_eq!(write.options.user_defined[xhttp::AMZ_OBJECT_TAGGING], "area=records");
    assert_eq!(*notifier.calls.lock(), [format!("deliver_entry {}", event::OBJECT_CREATED_POST)]);
}

#[tokio::test]
async fn a_browser_form_cannot_use_a_session_token_with_static_credentials() {
    use s3lite_types::reloc::api_errors::ERR_INVALID_TOKEN;

    let (request, objects, notifier) = form(&[("x-amz-security-token", "expired-session-token")]);

    let error = Adapter.post_object(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_INVALID_TOKEN).code());
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn an_invalid_tagging_document_and_the_retired_fanout_are_refused_before_a_write() {
    for (field, value, code) in [
        ("tagging", "<Tagging><TagSet>", ERR_MALFORMED_POST_REQUEST),
        (fanout_field(), "[]", ERR_NOT_IMPLEMENTED),
    ] {
        let (request, objects, notifier) = form(&[(field, value)]);

        assert_eq!(post_object(request).await.unwrap_err().code(), from_code(code).code());
        assert!(objects.asked().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn an_empty_form_file_is_stored_with_its_typed_metadata_and_the_requested_redirect() {
    let (mut request, objects, notifier) = form(&[]);
    request.input.body = None;
    request.input.content_length = None;
    request.input.metadata = Some(HashMap::from([("category".into(), "records".into())]));
    request.input.success_action_redirect = Some("https://app.example/uploaded".into());

    let response = Adapter.post_object(request).await.unwrap();

    assert!(!response.headers.contains_key(http::header::LOCATION));
    let writes = objects.put_writes.lock();
    let [write] = writes.as_slice() else {
        panic!("expected one empty file");
    };
    assert!(write.bytes.is_empty());
    assert_eq!(write.options.user_defined["X-Amz-Meta-Category"], "records");
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_CREATED_POST)]
    );
}

#[tokio::test]
async fn a_form_with_an_invalid_metadata_field_name_returns_malformed_post() {
    let (request, objects, notifier) = form(&[("x-amz-meta-report name", "backup")]);

    let error = Adapter.post_object(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_MALFORMED_POST_REQUEST).code());
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_signed_browser_upload_for_the_wrong_region_is_refused_before_writing() {
    let (request, objects, notifier) = form(&[("x-amz-credential", "fixture-root/20261130/us-east-1/s3/aws4_request")]);
    Prepared::of(&request.extensions).state.cells.cfg.site.write().region = "eu-west-1".into();

    let error = Adapter.post_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::AuthorizationHeaderMalformed);
    assert!(error.message().unwrap().contains("eu-west-1"));
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn a_browser_upload_with_a_wrong_content_md5_fails_before_the_object_is_stored() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    let digest = STANDARD.encode(Md5::digest(b"previous upload"));
    let (request, objects, notifier) = form(&[("content-md5", &digest)]);

    let error = Adapter.post_object(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::BadDigest);
    assert_eq!(objects.asked(), ["put_object document"]);
    assert!(objects.put_writes.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

/// SSE-C key material in form fields is held to the same rule as in headers: it is accepted over TLS only.
#[tokio::test]
async fn a_form_with_a_customer_key_is_accepted_over_tls_only() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use s3lite_types::reloc::api_errors::ERR_INSECURE_SSE_CUSTOMER_REQUEST;
    use std::sync::atomic::Ordering;

    let key = STANDARD.encode([31; 32]);
    let digest = STANDARD.encode(Md5::digest([31; 32]));
    let fields = [
        ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
        ("x-amz-server-side-encryption-customer-key", key.as_str()),
        ("x-amz-server-side-encryption-customer-key-md5", digest.as_str()),
    ];

    let (request, objects, notifier) = form(&fields);
    let error = Adapter.post_object(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_INSECURE_SSE_CUSTOMER_REQUEST).code());
    assert!(error.message().unwrap().contains("secure connection"));
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());

    let (request, objects, _) = form(&fields);
    Prepared::of(&request.extensions).state.cells.rt.is_tls.store(true, Ordering::SeqCst);

    Adapter.post_object(request).await.unwrap();

    assert_eq!(objects.asked(), ["put_object document"]);
    assert_ne!(objects.put_writes.lock()[0].bytes, BYTES, "the object is stored encrypted");
}
