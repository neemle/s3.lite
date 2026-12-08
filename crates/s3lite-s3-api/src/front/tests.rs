use super::*;
use axum::body::Body;
use axum::extract::Request;
use http::{Method, StatusCode, header};
use s3lite_services::cmd::{ErrorCodeMapExt, RequestsPool, VALID_SSE_REPLICATION_HEADERS};
use s3lite_types::reloc::api_errors::{ERR_INVALID_RESOURCE_NAME, ERROR_CODES};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::sync::Arc;
use std::{
    io,
    pin::Pin,
    task::{Context, Poll, ready},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};

/// The stack over a state that has no services installed: what is answered before an operation runs (headers,
/// validity, CORS, throttling) is exactly what the layers do.
fn stack_of() -> (&'static AppState, Stack) {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    (state, stack::build(state, service(state)))
}

fn request(method: Method, uri: &str, headers: &[(&str, &str)]) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "localhost:9000");
    for (k, header_value) in headers {
        builder = builder.header(*k, *header_value);
    }
    builder.body(Body::empty()).unwrap()
}

async fn answer(stack: &Stack, req: Request) -> (http::response::Parts, String) {
    let (head, body) = stack.clone().oneshot(req).await.unwrap().into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    (head, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn a_completed_download_audits_its_bytes_status_and_request_identity_once() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::{ScriptedObjects, StoredObject, request as prepared_request};
    use s3lite_ctx::Ctx;
    use s3lite_services::admin_types::logger::audit::Entry;
    use s3lite_services::internal::logger::target::loggertypes::{TARGET_HTTP, TargetStats, TargetType};
    use s3lite_services::internal::logger::{AUDIT_TARGETS, LogSink};
    use s3lite_types::cmd::ObjectInfo;
    use std::any::Any;

    const PATH: &str = "/records/audit-archive";
    #[derive(Default)]
    struct Capture(parking_lot::Mutex<Vec<Entry>>);
    #[async_trait::async_trait]
    impl LogSink for Capture {
        fn string(&self) -> String {
            "audit-test".into()
        }
        fn endpoint(&self) -> String {
            String::new()
        }
        fn stats(&self) -> TargetStats {
            TargetStats::default()
        }
        async fn initialize(&self, _: &Ctx) -> anyhow::Result<()> {
            Ok(())
        }
        fn is_online(&self, _: &Ctx) -> bool {
            true
        }
        fn cancel(&self) {}
        fn deliver_entry(&self, _: &Ctx, entry: &dyn Any) -> anyhow::Result<()> {
            if let Some(entry) = entry.downcast_ref::<Entry>().filter(|entry| entry.req_path == PATH) {
                self.0.lock().push(entry.clone());
            }
            Ok(())
        }
        fn type_(&self) -> TargetType {
            TARGET_HTTP
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }
    struct Registration(Arc<dyn LogSink>);
    impl Drop for Registration {
        fn drop(&mut self) {
            AUDIT_TARGETS.mu.write().retain(|sink| !Arc::ptr_eq(sink, &self.0));
        }
    }

    let capture = Arc::new(Capture::default());
    let registration = Registration(capture.clone());
    AUDIT_TARGETS.add_if_absent(registration.0.clone());
    let payload = b"audited report";
    let (prepared, _) = prepared_request(
        "GetObject",
        ("records", "audit-archive"),
        Method::GET,
        PATH,
        http::HeaderMap::new(),
        (),
        ScriptedObjects {
            stored_object: Some(StoredObject {
                info: ObjectInfo {
                    bucket: "records".into(),
                    name: "audit-archive".into(),
                    size: payload.len() as i64,
                    ..Default::default()
                },
                data: payload.to_vec(),
            }),
            ..Default::default()
        },
    );
    let state = Prepared::of(&prepared.extensions).state;
    let stack = stack::build(state, service(state));

    let (head, body) = answer(
        &stack,
        request(Method::GET, PATH, &[("user-agent", "s3lite-audit-test")]),
    )
    .await;

    assert_eq!(head.status, StatusCode::OK);
    assert_eq!(body.as_bytes(), payload);
    let entries = capture.0.lock();
    let [entry] = entries.as_slice() else {
        panic!("expected one audit entry for the download");
    };
    assert_eq!(entry.request_id, head.headers["x-amz-request-id"].to_str().unwrap());
    assert_eq!(entry.user_agent, "s3lite-audit-test");
    assert_eq!(entry.api.name, "GetObject");
    assert_eq!(
        (entry.api.bucket.as_str(), entry.api.object.as_str()),
        ("records", "audit-archive")
    );
    assert_eq!(entry.api.status_code, 200);
    assert_eq!(entry.api.output_bytes, payload.len() as i64);
}

struct MemoryConnection(DuplexStream);

impl hyper::rt::Read for MemoryConnection {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        mut target: hyper::rt::ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        let mut buffer = [0; 4096];
        let available = target.remaining().min(buffer.len());
        let mut read = ReadBuf::new(&mut buffer[..available]);
        ready!(Pin::new(&mut self.0).poll_read(cx, &mut read))?;
        target.put_slice(read.filled());
        Poll::Ready(Ok(()))
    }
}

impl hyper::rt::Write for MemoryConnection {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

#[tokio::test]
async fn the_hyper_front_serves_the_object_in_a_virtual_host_bucket() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::{ScriptedObjects, StoredObject, request as prepared_request};
    use s3lite_types::cmd::ObjectInfo;

    let payload = b"archived entry";
    let (prepared, objects) = prepared_request(
        "GetObject",
        ("records", "archive"),
        Method::GET,
        "/archive",
        http::HeaderMap::new(),
        (),
        ScriptedObjects {
            stored_object: Some(StoredObject {
                info: ObjectInfo {
                    bucket: "records".into(),
                    name: "archive".into(),
                    size: payload.len() as i64,
                    ..Default::default()
                },
                data: payload.to_vec(),
            }),
            ..Default::default()
        },
    );
    let state = Prepared::of(&prepared.extensions).state;
    state.cells.rt.domain_names.write().push("s3.example".into());
    let front = crate::front(state);
    let service = hyper::service::service_fn(|incoming| {
        let response = front.serve(incoming);
        async move { Ok::<_, std::convert::Infallible>(response.await) }
    });
    let (mut client, server) = tokio::io::duplex(4096);
    let connection = hyper::server::conn::http1::Builder::new().serve_connection(MemoryConnection(server), service);
    let read = async {
        client
            .write_all(
                b"GET /archive HTTP/1.1\r\nHost: records.s3.example\r\nRange: bytes=0-7\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        let mut answer = Vec::new();
        client.read_to_end(&mut answer).await.unwrap();
        answer
    };

    let (served, response) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(connection, read)
    })
    .await
    .unwrap();

    served.unwrap();
    let response = String::from_utf8(response).unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 206 Partial Content"), "{head}");
    assert!(head.contains("x-amz-request-id: "));
    assert!(head.contains("content-range: bytes 0-7/14"));
    assert_eq!(body.as_bytes(), &payload[..8]);
    assert_eq!(objects.asked(), ["get_object_n_info records archive"]);
}

#[tokio::test]
async fn every_reply_has_the_identity_and_security_headers() {
    let (_, stack) = stack_of();
    let (head, body) = answer(&stack, request(Method::GET, "/photos/cat.png", &[])).await;
    for name in [
        "x-amz-request-id",
        "server",
        "x-content-type-options",
        "strict-transport-security",
        "x-xss-protection",
    ] {
        assert!(head.headers.contains_key(name), "{name} missing");
    }
    let id = head.headers["x-amz-request-id"].to_str().unwrap();
    assert!(
        body.contains(&format!("<RequestId>{id}</RequestId>")),
        "the error document names the request id: {body}"
    );
    assert!(body.contains("<Resource>/photos/cat.png</Resource>"), "{body}");
}

#[tokio::test]
async fn a_dot_dot_component_is_refused_before_s3s_sees_it() {
    let (state, stack) = stack_of();
    let code = ERROR_CODES.to_api_err(ERR_INVALID_RESOURCE_NAME).code;
    for uri in ["/photos/a/../b", "/photos?list-type=2&prefix=a%2F..%2Fb"] {
        let (head, body) = answer(&stack, request(Method::GET, uri, &[])).await;
        assert_eq!(head.status, StatusCode::BAD_REQUEST);
        assert!(body.contains(&format!("<Code>{code}</Code>")), "{body}");
    }
    assert_eq!(
        state
            .tele
            .http_stats
            .rejected_requests_invalid
            .load(std::sync::atomic::Ordering::SeqCst),
        2
    );
}

#[tokio::test]
async fn a_host_header_with_an_invalid_port_gets_an_s3_error_document() {
    let (state, stack) = stack_of();
    let mut incoming = request(Method::GET, "/photos/cat.png", &[]);
    incoming.headers_mut().insert(header::HOST, "s3.example:99999".parse().unwrap());

    let (head, body) = answer(&stack, incoming).await;

    assert_eq!(head.status, StatusCode::BAD_REQUEST);
    assert!(body.contains("<Code>InvalidRequest</Code>"), "{body}");
    assert!(body.contains("port must be between 0 to 65535"), "{body}");
    assert_eq!(state.tele.http_stats.rejected_requests_invalid.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_browser_form_with_a_control_character_in_its_key_is_rejected() {
    let (_, stack) = stack_of();
    let form = "--upload\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\narchive\u{1}receipt\r\n\
                --upload\r\nContent-Disposition: form-data; name=\"file\"; filename=\"receipt\"\r\n\r\nreceipt\r\n--upload--\r\n";
    let incoming = Request::builder()
        .method(Method::POST)
        .uri("/photos")
        .header(header::HOST, "s3.example")
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=upload")
        .header(header::CONTENT_LENGTH, form.len())
        .body(Body::from(form))
        .unwrap();

    let (head, body) = answer(&stack, incoming).await;

    assert_eq!(head.status, StatusCode::BAD_REQUEST);
    assert!(body.contains("<Code>MalformedPOSTRequest</Code>"), "{body}");
}

#[tokio::test]
async fn a_reserved_metadata_header_is_refused() {
    let (_, stack) = stack_of();
    let name = format!("{RESERVED_METADATA_PREFIX}Anything");
    let (head, body) = answer(&stack, request(Method::PUT, "/photos/cat.png", &[(name.as_str(), "x")])).await;
    assert_eq!(head.status, StatusCode::BAD_REQUEST);
    assert!(body.contains("<Code>InvalidArgument</Code>"), "{body}");
}

#[tokio::test]
async fn the_front_counts_rejections_for_each_of_the_two_header_size_limits() {
    use std::sync::atomic::Ordering;

    let (state, stack) = stack_of();
    let metadata = "m".repeat(2 * 1024);
    let ordinary_header = "u".repeat(8 * 1024);
    for (name, value) in [("x-amz-meta-note", metadata.as_str()), ("user-agent", ordinary_header.as_str())] {
        let (head, body) = answer(&stack, request(Method::PUT, "/photos/cat.png", &[(name, value)])).await;

        assert_eq!(head.status, StatusCode::BAD_REQUEST);
        assert!(body.contains("<Code>MetadataTooLarge</Code>"), "{body}");
    }
    assert_eq!(state.tele.http_stats.rejected_requests_header.load(Ordering::SeqCst), 2);
    assert_eq!(state.tele.http_stats.rejected_requests_invalid.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_front_refuses_customer_encryption_headers_over_http() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use md5::{Digest, Md5};

    let (_, stack) = stack_of();
    let customer_key = [31; 32];
    let key = STANDARD.encode(customer_key);
    let digest = STANDARD.encode(Md5::digest(customer_key));
    for prefix in ["x-amz-server-side-encryption", "x-amz-copy-source-server-side-encryption"] {
        let algorithm_header = format!("{prefix}-customer-algorithm");
        let key_header = format!("{prefix}-customer-key");
        let digest_header = format!("{prefix}-customer-key-md5");
        let mut incoming = request(Method::PUT, "/photos/cat.png", &[
            (&algorithm_header, "AES256"), (&key_header, &key), (&digest_header, &digest),
        ]);
        if prefix.starts_with("x-amz-copy-source") {
            incoming.headers_mut().insert("x-amz-copy-source", "/photos/source.png".parse().unwrap());
        }

        let (head, body) = answer(&stack, incoming).await;

        assert_eq!(head.status, StatusCode::BAD_REQUEST);
        assert!(body.contains("<Code>InvalidRequest</Code>"), "{body}");
        assert!(body.contains("must be made over a secure connection"), "{body}");
    }
}

/// A client can never set an internal key under either spelling of the prefix; the SSE headers a replication peer sends
/// name the internal key (either spelling of it passes the guard).
#[tokio::test]
async fn the_internal_prefix_is_refused_under_either_spelling() {
    let (_, stack) = stack_of();
    for key in [
        "X-S3lite-Internal-Server-Side-Encryption-Context",
        "x-s3lite-internal-compression",
        "X-Minio-Internal-Server-Side-Encryption-Context",
        "x-minio-internal-compression",
        "X-MINIO-INTERNAL-actual-size",
    ] {
        let (head, _) = answer(&stack, request(Method::PUT, "/photos/cat.png", &[(key, "x")])).await;
        assert_eq!(head.status, StatusCode::BAD_REQUEST, "{key} must be refused");
    }
    for key in [
        "X-Minio-Internal-Server-Side-Encryption-Sealed-Key",
        "X-S3lite-Internal-Server-Side-Encryption-Sealed-Key",
    ] {
        let (head, _) = answer(&stack, request(Method::PUT, "/photos/cat.png", &[(key, "x")])).await;
        assert_ne!(head.status, StatusCode::BAD_REQUEST, "{key} is a replication header");
    }
}

#[tokio::test]
async fn a_replication_header_does_not_excuse_a_reserved_one() {
    let (_, stack) = stack_of();
    let replica = VALID_SSE_REPLICATION_HEADERS.keys().next().unwrap().clone();
    let reserved = format!("{RESERVED_METADATA_PREFIX}Anything");
    let headers = [(replica.as_str(), "x"), (reserved.as_str(), "y")];
    let (head, _) = answer(&stack, request(Method::PUT, "/photos/cat.png", &headers)).await;
    assert_eq!(head.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_url_with_a_broken_escape_is_refused() {
    let (_, stack) = stack_of();
    let (head, _) = answer(&stack, request(Method::GET, "/photos/x/%zz/../y", &[])).await;
    assert_eq!(head.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn two_authentication_types_are_refused() {
    let (_, stack) = stack_of();
    let uri = "/photos/cat.png?X-Amz-Credential=ak%2F20260101%2Fus-east-1%2Fs3%2Faws4_request";
    let (head, body) = answer(
        &stack,
        request(Method::GET, uri, &[("authorization", "AWS4-HMAC-SHA256 Credential=ak")]),
    )
    .await;
    assert_eq!(head.status, StatusCode::BAD_REQUEST);
    assert!(body.contains("multiple authentication types"), "{body}");
}

#[tokio::test]
async fn a_preflight_is_answered_by_the_global_policy() {
    let (_, stack) = stack_of();
    let origin = "https://app.example.com";
    let req = request(
        Method::OPTIONS,
        "/photos/cat.png",
        &[("origin", origin), ("access-control-request-method", "PUT")],
    );
    let (head, _) = answer(&stack, req).await;
    assert_eq!(head.status, StatusCode::OK);
    assert_eq!(head.headers["access-control-allow-origin"], origin);
    assert_eq!(head.headers["access-control-allow-credentials"], "true");
    assert!(
        head.headers["access-control-allow-methods"]
            .to_str()
            .unwrap()
            .contains("PUT")
    );
}

/// The front claims every request that no surface took, so the shapes the old claims table left to the old router are
/// answered by s3s with an S3 error document (never a bare 404 of a router).
#[tokio::test]
async fn requests_of_no_known_operation_are_s3_error_documents() {
    let (_, stack) = stack_of();
    let shapes = [
        (Method::POST, "/photos?bogus"),
        (Method::PATCH, "/photos/cat.png"),
        (Method::GET, "/s3lite/anything/at/all"),
        (Method::PUT, "/photos/cat.png?torrent"),
        (Method::GET, "//"),
    ];
    for (method, uri) in shapes {
        let (head, body) = answer(&stack, request(method.clone(), uri, &[])).await;
        assert!(
            head.status.is_client_error() || head.status.is_server_error(),
            "{method} {uri}: {}",
            head.status
        );
        assert!(
            body.contains("<Error>") && body.contains("<RequestId>"),
            "{method} {uri}: {body}"
        );
        assert!(head.headers.contains_key("x-amz-request-id"), "{method} {uri}");
    }
}

#[tokio::test]
async fn the_front_reports_a_recognized_but_unsupported_operation_as_not_implemented() {
    let (_, stack) = stack_of();

    let (head, body) = answer(&stack, request(Method::GET, "/photos/cat.png?torrent", &[])).await;

    assert_eq!(head.status, StatusCode::NOT_IMPLEMENTED);
    assert!(body.contains("<Code>NotImplemented</Code>"), "{body}");
    assert!(head.headers.contains_key("x-amz-request-id"));
}

#[tokio::test]
async fn an_actual_request_with_an_origin_gets_the_global_headers() {
    let (_, stack) = stack_of();
    // a request of no known operation is answered by s3s itself: the layers around it see a response and not a panic
    let (head, _) = answer(
        &stack,
        request(Method::PATCH, "/photos/cat.png", &[("origin", "https://a.example.org")]),
    )
    .await;
    assert_eq!(head.headers["access-control-allow-origin"], "https://a.example.org");
    assert!(
        head.headers["access-control-expose-headers"]
            .to_str()
            .unwrap()
            .contains("x-amz-request-id")
    );
}

#[tokio::test]
async fn a_panic_of_a_handler_is_an_s3_error_document() {
    let (_, stack) = stack_of();
    // PutBucketPolicy of an anonymous caller asks the bucket policy system, which a bare state does not have
    let (head, body) = answer(&stack, request(Method::PUT, "/photos?policy", &[])).await;
    assert!(head.status.is_server_error(), "{}", head.status);
    assert!(
        body.starts_with("<?xml") && body.contains("<Error>") && body.contains("<RequestId>"),
        "{body}"
    );
}

#[tokio::test]
async fn the_throttle_answers_with_its_limits_and_gives_the_slot_back() {
    let (state, stack) = stack_of();
    let pool = Arc::new(RequestsPool::new(3));
    state.cells.cfg.api_config.mu.write().requests_pool = Some(pool.clone());
    let response = stack
        .clone()
        .oneshot(request(Method::PATCH, "/photos/cat.png", &[]))
        .await
        .unwrap();
    assert_eq!(response.headers()["x-ratelimit-limit"], "3");
    drop(response);
    assert_eq!(pool.len(), 0);
}

#[tokio::test]
async fn a_maintenance_freeze_holds_requests_until_the_last_release() {
    let (state, stack) = stack_of();
    let uri = "/photos/cat.png";
    let (expected, _) = answer(&stack, request(Method::GET, uri, &[])).await;
    state.life.freeze_services();
    state.life.freeze_services();
    let mut waiting = std::pin::pin!(answer(&stack, request(Method::GET, uri, &[])));

    assert!(futures::poll!(&mut waiting).is_pending());
    state.life.unfreeze_services();
    assert!(futures::poll!(&mut waiting).is_pending());
    state.life.unfreeze_services();

    let (head, _) = tokio::time::timeout(std::time::Duration::from_secs(5), waiting).await.unwrap();
    assert_eq!(head.status, expected.status);
    assert!(head.headers.contains_key("x-amz-request-id"));
}

#[tokio::test]
async fn an_object_speed_test_can_measure_reads_during_a_maintenance_freeze() {
    use s3lite_services::cmd::GLOBAL_OBJECT_PERF_USER_METADATA;

    let (state, stack) = stack_of();
    let uri = "/photos/cat.png";
    let (normal, _) = answer(&stack, request(Method::GET, uri, &[])).await;
    state.life.freeze_services();

    let (performance, _) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        answer(&stack, request(Method::GET, uri, &[(GLOBAL_OBJECT_PERF_USER_METADATA.get(), "true")])),
    ).await.unwrap();

    assert_eq!(performance.status, normal.status);
    assert!(performance.headers.contains_key("x-amz-request-id"));
    state.life.unfreeze_services();
}

#[tokio::test]
async fn a_saturated_request_pool_reports_the_limit_after_the_wait_deadline() {
    let (state, stack) = stack_of();
    let pool = Arc::new(RequestsPool::new(1));
    state.cells.cfg.api_config.mu.write().requests_pool = Some(pool.clone());
    let in_use = pool.sem.clone().acquire_owned().await.unwrap();

    let (head, body) = answer(&stack, request(Method::GET, "/photos/cat.png", &[])).await;

    assert_eq!(head.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(body.contains("<Code>TooManyRequests</Code>"), "{body}");
    assert_eq!(head.headers["x-ratelimit-limit"], "1");
    assert_eq!(head.headers["x-ratelimit-remaining"], "0");
    drop(in_use);
    assert_eq!(pool.len(), 0);
}

#[tokio::test]
async fn the_http_10_bucket_head_can_omit_host_in_ci() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
    use s3lite_types::cmd::BucketInfo;
    use std::sync::atomic::Ordering;

    for ci in [true, false] {
        let (template, objects, _) = request_with_metadata(
            "HeadBucket", ("records", ""), Method::HEAD, "/records", http::HeaderMap::new(), (),
            ScriptedObjects { bucket: Some(BucketInfo { name: "records".into(), ..Default::default() }), ..Default::default() },
            ScriptPolicy::default(), ScriptMetadata::default(),
        );
        let state = Prepared::of(&template.extensions).state;
        state.cells.rt.is_cicd.store(ci, Ordering::SeqCst);
        let request = Request::builder().method(Method::HEAD).uri("/records").version(http::Version::HTTP_10)
            .body(Body::empty()).unwrap();

        let (response, _) = answer(&stack::build(state, service(state)), request).await;

        if ci {
            assert_eq!(response.status, StatusCode::OK);
            assert_eq!(response.headers["x-amz-bucket-region"], "us-east-1");
            assert_eq!(objects.asked(), ["get_bucket_info records"]);
        } else {
            assert_eq!(response.status, StatusCode::BAD_REQUEST);
            assert!(objects.asked().is_empty());
        }
    }
}

#[tokio::test]
async fn a_listing_can_use_dot_dot_as_its_delimiter() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
    use s3lite_types::cmd::ListObjectsV2Info;

    const URI: &str = "/records?list-type=2&delimiter=..";
    let (template, objects, _) = request_with_metadata(
        "ListObjectsV2", ("records", ""), Method::GET, URI, http::HeaderMap::new(), (),
        ScriptedObjects {
            bucket: Some(s3lite_types::cmd::BucketInfo::default()),
            listing_v2: ListObjectsV2Info { prefixes: vec!["archive..".into()], ..Default::default() },
            ..Default::default()
        },
        ScriptPolicy::default(), ScriptMetadata::default(),
    );
    let state = Prepared::of(&template.extensions).state;

    let (response, body) = answer(&stack::build(state, service(state)), request(Method::GET, URI, &[])).await;

    assert_eq!(response.status, StatusCode::OK, "{body}");
    assert!(body.contains("<Delimiter>..</Delimiter>"), "{body}");
    assert!(body.contains("<CommonPrefixes><Prefix>archive..</Prefix></CommonPrefixes>"), "{body}");
    assert_eq!(objects.asked().len(), 2, "the bucket is checked before its keys are listed");
}

#[tokio::test]
async fn the_api_statistics_count_an_identified_request() {
    let (state, stack) = stack_of();
    let (head, _) = answer(&stack, request(Method::GET, "/photos/cat.png", &[])).await;
    let stats = state.tele.http_stats.to_server_http_stats(false);
    assert_eq!(
        stats.total_s3_requests.api_stats.get("GetObject"),
        Some(&1),
        "{:?} {}",
        stats.total_s3_requests,
        head.status
    );
    assert_eq!(
        stats
            .current_s3_requests
            .api_stats
            .get("GetObject")
            .copied()
            .unwrap_or(0),
        0
    );
}

#[tokio::test]
async fn a_download_of_an_existing_bucket_is_counted_and_traced_at_the_serving_node() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, StoredObject, request_with_metadata};
    use s3lite_services::admin_types::TRACE_S3;
    use s3lite_services::cmd::BucketMetadata;
    use s3lite_time::Timestamp;
    use s3lite_types::cmd::ObjectInfo;
    use std::sync::atomic::Ordering;
    use tokio_util::sync::CancellationToken;

    const URI: &str = "/records/archive%2Freceipt";
    const KEY: &str = "archive/receipt";
    const BYTES: &[u8] = b"archive transaction";
    let (template, objects, _) = request_with_metadata(
        "GetObject",
        ("records", KEY),
        Method::GET,
        URI,
        http::HeaderMap::new(),
        (),
        ScriptedObjects {
            stored_object: Some(StoredObject {
                info: ObjectInfo { bucket: "records".into(), name: KEY.into(), size: BYTES.len() as i64, ..Default::default() },
                data: BYTES.to_vec(),
            }),
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            cached_bucket: Some(BucketMetadata { name: "records".into(), created: Timestamp::now(), ..Default::default() }),
            ..Default::default()
        },
    );
    let state = Prepared::of(&template.extensions).state;
    state.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    *state.cells.rt.local_node_name.write() = "node-2.s3.example:443".into();
    let host_id = hex::encode("node-2.s3.example:443");
    *state.cells.rt.local_node_name_hex.write() = host_id.clone();
    let (sender, mut received) = tokio::sync::mpsc::channel(1);
    let disconnect = CancellationToken::new();
    state.tele.trace.subscribe(TRACE_S3, sender, disconnect.clone(), None).unwrap();

    let stack = stack::build(state, service(state));
    let (head, body) = answer(&stack, request(Method::GET, URI, &[])).await;

    assert_eq!(head.status, StatusCode::OK);
    assert_eq!(head.headers["x-amz-id-2"], host_id);
    assert_eq!(body.as_bytes(), BYTES);
    assert_eq!(objects.asked(), ["get_object_n_info records archive/receipt"]);
    let stats = state.tele.bucket_http_stats.load("records");
    assert_eq!(stats.total_s3_requests.get_value("GetObject"), 1);
    assert_eq!(stats.current_s3_requests.get_value("GetObject"), 0);
    let event = tokio::time::timeout(std::time::Duration::from_secs(5), received.recv())
        .await
        .unwrap()
        .unwrap();
    disconnect.cancel();
    assert_eq!(event.node_name, "node-2.s3.example");
    assert_eq!(event.func_name, "s3.GetObject");
    assert_eq!(event.path, URI);
    let http = event.http.unwrap();
    assert_eq!(http.resp_info.status_code, 200);
    assert_eq!(http.resp_info.headers["x-amz-request-id"], head.headers["x-amz-request-id"]);
    assert_eq!(http.call_stats.output_bytes, BYTES.len() as isize);
}
