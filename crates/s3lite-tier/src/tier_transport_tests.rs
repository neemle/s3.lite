use crate::{AppState, new_warm_backend, new_warm_backend_s3, new_warm_backend_srv};
use anyhow::Result;
use async_trait::async_trait;
use http::{HeaderMap, HeaderValue, Method, Request, Response, Uri, header};
use s3lite_admin_types as admin;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, body_reader, full_body};
use s3lite_ports::cmd::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::cmd::{BucketNotFound, ObjectNotFound};
use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use tokio::io::AsyncReadExt;

const ENDPOINT: &str = "http://cold.example:9000";
const VERSION: &str = "stored-version";

struct RequestRecord {
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Vec<u8>,
}

struct MemoryTransport {
    replies: Mutex<VecDeque<Response<&'static str>>>,
    calls: Mutex<Vec<RequestRecord>>,
}

#[async_trait]
impl RoundTripper for MemoryTransport {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        let (parts, stream) = request.into_parts();
        let mut body = Vec::new();
        body_reader(stream).read_to_end(&mut body).await?;
        self.calls.lock().unwrap().push(RequestRecord {
            method: parts.method,
            uri: parts.uri.clone(),
            headers: parts.headers,
            body,
        });
        let response = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected tier request to {}", parts.uri));
        Ok(response.map(|body| full_body(body.into())))
    }
}

fn attach<const N: usize>(app: &AppState, responses: [Response<&'static str>; N]) -> Arc<MemoryTransport> {
    let transport = Arc::new(MemoryTransport {
        replies: Mutex::new(responses.into()),
        calls: Mutex::new(Vec::new()),
    });
    app.repl.remote_target_transport.svc_set(Some(transport.clone()));
    transport
}

fn reply(status: u16, body: &'static str, headers: &[(&'static str, &'static str)]) -> Response<&'static str> {
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_LENGTH, body.len());
    for &(name, value) in headers {
        response = response.header(name, value);
    }
    response.body(body).unwrap()
}

fn uploaded() -> Response<&'static str> {
    reply(200, "", &[("etag", "\"test\""), ("x-amz-version-id", VERSION)])
}

fn listing(body: &'static str) -> Response<&'static str> {
    reply(200, body, &[("content-type", "application/xml")])
}

fn object(status: u16, bytes: &'static str, range: Option<&'static str>) -> Response<&'static str> {
    let mut response = reply(
        status,
        bytes,
        &[
            ("last-modified", "Tue, 02 Jan 2024 03:04:05 GMT"),
            ("etag", "\"test\""),
            ("x-amz-version-id", VERSION),
        ],
    );
    if let Some(range) = range {
        response
            .headers_mut()
            .insert(header::CONTENT_RANGE, HeaderValue::from_static(range));
    }
    response
}

fn config() -> admin::TierS3 {
    admin::TierS3 {
        endpoint: ENDPOINT.into(),
        bucket: "bucket".into(),
        prefix: "tier/".into(),
        region: "us-east-1".into(),
        access_key: "test-access".into(),
        secret_key: "test-secret".into(),
        storage_class: "STANDARD_IA".into(),
        ..Default::default()
    }
}

fn remote_config() -> admin::TierSrv {
    let source = config();
    admin::TierSrv {
        endpoint: source.endpoint,
        bucket: source.bucket,
        prefix: source.prefix,
        access_key: source.access_key,
        secret_key: source.secret_key,
        ..Default::default()
    }
}

#[tokio::test]
async fn the_s3_tier_sends_metadata_and_reads_a_range_of_the_returned_version() {
    let app = AppState::new();
    let transport = attach(&app, [uploaded(), object(206, "cde", Some("bytes 2-4/8"))]);
    let tier = new_warm_backend_s3(&app.repl, config(), "COLD").unwrap();
    let bytes = Box::new(Cursor::new(b"abcdefgh"));
    let metadata = HashMap::from([("project".to_owned(), "archive".to_owned())]);

    let version = tier.put_with_meta("album", bytes, 8, metadata).await.unwrap();
    let range = WarmBackendGetOpts {
        start_offset: 2,
        length: 3,
    };
    let mut response = tier.get_value("album", version.clone(), range).await.unwrap();
    let mut body = Vec::new();
    response.read_to_end(&mut body).await.unwrap();

    assert_eq!(version.0, VERSION);
    assert_eq!(body, b"cde");
    let calls = transport.calls.lock().unwrap();
    assert_eq!(calls[0].method, Method::PUT);
    assert_eq!(calls[0].uri.path(), "/bucket/tier/album");
    assert_eq!(calls[0].headers["x-amz-meta-project"], "archive");
    assert_eq!(calls[0].headers["x-amz-storage-class"], "STANDARD_IA");
    assert_eq!(calls[0].body, b"abcdefgh");
    assert_eq!(calls[1].method, Method::GET);
    assert_eq!(calls[1].uri.query(), Some("versionId=stored-version"));
    assert_eq!(calls[1].headers[header::RANGE], "bytes=2-4");
}

#[tokio::test]
async fn an_s3_missing_object_reports_the_remote_bucket_and_prefixed_key() {
    let app = AppState::new();
    let transport = attach(&app, [reply(404, "<Error><Code>NoSuchKey</Code></Error>", &[])]);
    let tier = new_warm_backend_s3(&app.repl, config(), "COLD").unwrap();
    let result = tier
        .get_value("missing", RemoteVersionID::default(), WarmBackendGetOpts::default())
        .await;

    let error = result.err().expect("the object was missing");
    let missing = error.downcast_ref::<ObjectNotFound>().expect("translated object error");
    assert_eq!((&*missing.bucket, &*missing.object), ("bucket", "tier/missing"));
    let calls = transport.calls.lock().unwrap();
    assert_eq!(calls[0].uri.path(), "/bucket/tier/missing");
    assert!(!calls[0].headers.contains_key(header::RANGE));
}

#[tokio::test]
async fn s3_usage_looks_for_objects_or_prefixes_under_the_destination() {
    let app = AppState::new();
    let transport = attach(
        &app,
        [
            listing("<ListBucketResult/>"),
            listing("<ListBucketResult><Contents><Key>tier/album</Key></Contents></ListBucketResult>"),
            listing("<ListBucketResult><CommonPrefixes><Prefix>tier/a/</Prefix></CommonPrefixes></ListBucketResult>"),
            reply(404, "<Error><Code>NoSuchBucket</Code></Error>", &[]),
        ],
    );
    let tier = new_warm_backend_s3(&app.repl, config(), "COLD").unwrap();

    assert!(!tier.in_use().await.unwrap());
    assert!(tier.in_use().await.unwrap());
    assert!(tier.in_use().await.unwrap());
    let error = tier.in_use().await.unwrap_err();
    assert_eq!(error.downcast_ref::<BucketNotFound>().unwrap().bucket, "bucket");
    for call in transport.calls.lock().unwrap().iter() {
        let query: HashMap<_, _> = url::form_urlencoded::parse(call.uri.query().unwrap().as_bytes()).collect();
        assert_eq!(query["prefix"], "tier");
        assert_eq!(query["max-keys"], "1");
    }
}

#[tokio::test]
async fn a_remote_tier_delegates_read_delete_and_usage_to_its_s3_destination() {
    let app = AppState::new();
    let transport = attach(
        &app,
        [
            reply(200, "<LocationConstraint>us-east-1</LocationConstraint>", &[]),
            uploaded(),
            object(200, "cold", None),
            reply(204, "", &[]),
            listing("<ListBucketResult/>"),
        ],
    );
    let tier = new_warm_backend_srv(&app.repl, remote_config(), "COLD").unwrap();
    let version = tier.put("album", Box::new(Cursor::new(b"cold")), 4).await.unwrap();
    let mut body = tier
        .get_value("album", version.clone(), WarmBackendGetOpts::default())
        .await
        .unwrap();
    let mut output = String::new();
    body.read_to_string(&mut output).await.unwrap();
    tier.remove_entries("album", version).await.unwrap();
    assert!(!tier.in_use().await.unwrap());

    assert_eq!(output, "cold");
    let calls = transport.calls.lock().unwrap();
    assert_eq!(calls[1].body, b"cold");
    assert_eq!(calls[3].method, Method::DELETE);
    assert_eq!(calls[3].uri.query(), Some("versionId=stored-version"));
}

#[tokio::test]
async fn a_remote_tier_refuses_an_object_larger_than_its_multipart_limit() {
    let app = AppState::new();
    let transport = attach(&app, []);
    let tier = new_warm_backend_srv(&app.repl, remote_config(), "COLD").unwrap();
    let length = crate::warm_backend_remote::MAX_MULTIPART_PUT_OBJECT_SIZE + 1;

    let error = tier
        .put("oversized", Box::new(tokio::io::empty()), length)
        .await
        .unwrap_err();

    assert_eq!(error.to_string(), "entity too large");
    assert!(transport.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_tier_probe_removes_its_written_version_before_returning_the_backend() {
    let app = AppState::new();
    let transport = attach(&app, [uploaded(), object(200, "s3.li", None), reply(204, "", &[])]);
    let cfg = admin::TierConfig {
        name: "COLD".into(),
        type_: admin::S3,
        s3: Some(config()),
        ..Default::default()
    };

    assert!(new_warm_backend(&app.repl, cfg, true).await.is_ok());

    let calls = transport.calls.lock().unwrap();
    assert_eq!(
        calls.iter().map(|call| call.method.as_str()).collect::<Vec<_>>(),
        ["PUT", "GET", "DELETE"]
    );
    assert!(calls.iter().all(|call| call.uri.path() == "/bucket/tier/probeobject"));
    assert_eq!(calls[2].uri.query(), Some("versionId=stored-version"));
}

#[tokio::test]
async fn a_tier_probe_reports_denied_upload_permissions() {
    let app = AppState::new();
    let transport = attach(&app, [reply(403, "<Error><Code>AccessDenied</Code></Error>", &[])]);
    let cfg = admin::TierConfig {
        name: "COLD".into(),
        type_: admin::S3,
        s3: Some(config()),
        ..Default::default()
    };

    let result = new_warm_backend(&app.repl, cfg, true).await;

    let error = result.err().expect("a denied write prevents adding the tier");
    assert_eq!(
        error.downcast_ref::<s3lite_ports::cmd::TierPermErr>().unwrap().op,
        s3lite_ports::cmd::TIER_PUT
    );
    assert_eq!(transport.calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_remote_upload_and_an_s3_delete_preserve_missing_destination_errors() {
    let app = AppState::new();
    let missing_bucket = "<Error><Code>NoSuchBucket</Code></Error>";
    let transport = attach(
        &app,
        [
            reply(200, "<LocationConstraint>us-east-1</LocationConstraint>", &[]),
            reply(404, missing_bucket, &[]),
            reply(404, missing_bucket, &[]),
        ],
    );
    let remote = new_warm_backend_srv(&app.repl, remote_config(), "COLD").unwrap();
    let s3 = new_warm_backend_s3(&app.repl, config(), "COLD").unwrap();
    let upload = remote
        .put("album", Box::new(Cursor::new(b"cold")), 4)
        .await
        .unwrap_err();
    let delete = s3
        .remove_entries("album", RemoteVersionID::default())
        .await
        .unwrap_err();

    for error in [&upload, &delete] {
        assert_eq!(error.downcast_ref::<BucketNotFound>().unwrap().bucket, "bucket");
    }
    let calls = transport.calls.lock().unwrap();
    assert_eq!(calls[1].method, Method::PUT);
    assert_eq!(calls[2].method, Method::DELETE);
    assert_eq!(calls[2].uri.query(), None, "a versionless delete keeps the query empty");
}
