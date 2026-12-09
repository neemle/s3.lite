use super::*;

pub(super) const URI: &str = "/records/archive.csv?select&select-type=2";
pub(super) const CSV: &[u8] = b"name,flag\narchive,keep\nobsolete,remove\n";

fn fixture() -> (stack::Stack, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    fixture_with(stored(), ScriptPolicy::default())
}

pub(super) fn stored() -> ScriptedObjects {
    let info = ObjectInfo {
        bucket: "records".into(),
        name: "archive.csv".into(),
        size: CSV.len() as i64,
        ..Default::default()
    };
    ScriptedObjects {
        object: Some(info.clone()),
        stored_object: Some(StoredObject {
            info,
            data: CSV.to_vec(),
        }),
        ..Default::default()
    }
}

pub(super) fn fixture_with(
    script: ScriptedObjects,
    policy: ScriptPolicy,
) -> (stack::Stack, Arc<ScriptedObjects>, Arc<ScriptNotifier>) {
    let (setup, objects, _, notifier) = request_with_notifier(
        "SelectObjectContent",
        ("records", "archive.csv"),
        Method::POST,
        URI,
        headers(&[]),
        (),
        script,
        policy,
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );
    let state = Prepared::of(&setup.extensions).state;
    (stack::build(state, front::service(state)), objects, notifier)
}

pub(super) fn request(expression: &str, range: Option<&str>) -> http::Request<Body> {
    select_request(expression, "SQL", range)
}

#[tokio::test]
async fn an_anonymous_select_with_list_permission_can_distinguish_absence_from_a_read_failure() {
    use s3lite_services::pkg::policy;
    use s3lite_types::cmd::{InsufficientReadQuorum, ObjectNotFound};

    let (request, _, _, _) = request_with_notifier(
        "SelectObjectContent", ("records", "archive.csv"), Method::POST, URI, headers(&[]), (),
        ScriptedObjects::default(), ScriptPolicy::default(), ScriptMetadata::default(), ScriptNotifier::default(),
    );
    let reader = Read::open(Cx::of(&request), ("records", "archive.csv"), true).await.unwrap();
    // GET was allowed when the request entered storage. The new policy only allows listing.
    reader.cx.state.buckets.policy_sys.svc_set(Some(Arc::new(ScriptPolicy {
        only: Some(vec![policy::LIST_BUCKET_ACTION]), ..Default::default()
    })));
    let missing = ObjectNotFound { bucket: "records".into(), object: "archive.csv".into(), ..Default::default() }.into();
    let unavailable = InsufficientReadQuorum::default().into();

    assert_eq!(read_failure(&reader, &missing).await.code(), &S3ErrorCode::NoSuchKey);
    assert_eq!(read_failure(&reader, &unavailable).await.code(), &S3ErrorCode::AccessDenied);
}

fn select_request(expression: &str, language: &str, range: Option<&str>) -> http::Request<Body> {
    let body = format!(
        "<SelectObjectContentRequest><Expression>{expression}</Expression><ExpressionType>{language}</ExpressionType>\
        <InputSerialization><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV></InputSerialization>\
        <OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>"
    );
    let mut request = http::Request::post(URI)
        .header("host", "s3.example")
        .header("content-type", "application/xml")
        .header("content-length", body.len());
    if let Some(range) = range {
        request = request.header("range", range);
    }
    request.body(Body::from(body)).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn select_streams_matching_csv_rows_and_releases_the_read_lock() {
    let (stack, objects, notifier) = fixture();
    let request = request("SELECT s.name FROM S3Object s WHERE s.flag = 'keep'", None);

    let response = stack.oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 8192).await.unwrap();

    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let events = FrameDecoder::default()
        .push(&body)
        .into_iter()
        .collect::<S3Result<Vec<_>>>()
        .unwrap();
    let mut records = Vec::new();
    for event in &events {
        if let SelectObjectContentEvent::Records(message) = event {
            records.extend_from_slice(message.payload.as_deref().unwrap());
        }
    }
    assert_eq!(records, b"archive\n");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, SelectObjectContentEvent::Stats(_)))
    );
    assert!(matches!(events.last(), Some(SelectObjectContentEvent::End(_))));
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert!(
        objects
            .asked()
            .iter()
            .any(|call| call == "get_object_n_info records archive.csv")
    );
    assert_eq!(
        *notifier.calls.lock(),
        [format!("deliver_entry {}", event::OBJECT_ACCESSED_GET)]
    );
}

#[tokio::test]
async fn select_rejects_request_ranges_before_taking_the_read_lock() {
    let (stack, objects, _) = fixture();

    let response = stack
        .oneshot(request("SELECT * FROM S3Object", Some("bytes=0-8")))
        .await
        .unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let xml = String::from_utf8_lossy(&body);

    assert_eq!(status, StatusCode::BAD_REQUEST, "{xml}");
    assert!(xml.contains("<Code>UnsupportedRangeHeader</Code>"), "{xml}");
    assert!(objects.asked().is_empty());
    assert!(objects.locker.calls.lock().is_empty());
}

#[tokio::test]
async fn select_rejects_managed_encryption_write_headers_before_reading_the_object() {
    for encryption in ["AES256", "aws:kms"] {
        let (stack, objects, notifier) = fixture();
        let mut request = request("SELECT * FROM S3Object", None);
        request.headers_mut().insert(
            "x-amz-server-side-encryption",
            http::HeaderValue::from_static(encryption),
        );

        let response = stack.oneshot(request).await.unwrap();

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
        assert!(String::from_utf8_lossy(&body).contains("<Code>BadRequest</Code>"));
        assert!(objects.asked().is_empty());
        assert!(objects.locker.calls.lock().is_empty());
        assert!(notifier.calls.lock().is_empty());
    }
}

#[tokio::test]
async fn select_rejects_an_invalid_version_before_reading_the_object() {
    let (stack, objects, notifier) = fixture();
    let mut request = request("SELECT * FROM S3Object", None);
    *request.uri_mut() = "/records/archive.csv?select&select-type=2&versionId=yesterday".parse().unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    let error = String::from_utf8_lossy(&body);
    assert!(error.contains("<Code>InvalidArgument</Code>"), "{error}");
    assert!(error.contains("Invalid version id specified"), "{error}");
    assert!(objects.asked().is_empty());
    assert!(objects.locker.calls.lock().is_empty());
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn select_returns_the_engine_error_for_an_unsupported_expression_type_and_unlocks() {
    let (stack, objects, notifier) = fixture();

    let response = stack
        .oneshot(select_request("SELECT * FROM S3Object", "XPath", None))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>InvalidExpressionType</Code>"));
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert_eq!(
        objects.asked(),
        [
            "new_object_ns_lock records archive.csv",
            "get_object_info records archive.csv"
        ]
    );
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn select_reports_bad_compression_and_closes_the_object_reader() {
    let (stack, objects, notifier) = fixture();
    let xml = "<SelectObjectContentRequest><Expression>SELECT * FROM S3Object</Expression><ExpressionType>SQL</ExpressionType>\
        <InputSerialization><CompressionType>GZIP</CompressionType><CSV/></InputSerialization>\
        <OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>";
    let request = http::Request::post(URI)
        .header("host", "s3.example")
        .header("content-type", "application/xml")
        .header("content-length", xml.len())
        .body(Body::from(xml))
        .unwrap();

    let response = stack.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>InvalidCompressionFormat</Code>"));
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    tokio::time::timeout(std::time::Duration::from_secs(1), objects.read_closed.notified())
        .await
        .expect("the reader closes when the compression header does not match the object");
    assert!(notifier.calls.lock().is_empty());
}

#[tokio::test]
async fn select_of_a_missing_object_releases_the_read_lock_and_returns_not_found() {
    let (stack, objects, notifier) = fixture_with(ScriptedObjects::default(), ScriptPolicy::default());

    let response = stack.oneshot(request("SELECT * FROM S3Object", None)).await.unwrap();

    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
    assert!(String::from_utf8_lossy(&body).contains("<Code>NoSuchKey</Code>"));
    assert_eq!(*objects.locker.calls.lock(), ["get_r_lock", "r_unlock"]);
    assert_eq!(
        objects.asked(),
        [
            "new_object_ns_lock records archive.csv",
            "get_object_info records archive.csv"
        ]
    );
    assert!(notifier.calls.lock().is_empty());
}
