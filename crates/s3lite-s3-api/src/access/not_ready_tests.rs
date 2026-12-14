//! The window between the start of the listener and the object layer: every S3 operation answers what the original server
//! answers in it (503 ServerNotInitialized, ahead of authorization), and none gets there by a panic.
use super::*;
use crate::access_table::PLAIN_ACTIONS;
use crate::stack::{self, Stack};
use axum::body::Body;
use http::StatusCode;
use s3lite_services::cmd::{new_bucket_metadata_sys, new_iam_handle, new_policy_sys_over};
use s3lite_services::s3_client::signer::{SignParams, SignRequest, sign_v4};
use s3lite_time::Timestamp;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::{Arc, Once};
use tower::ServiceExt as _;

const HOST: &str = "s3.example";
const BOUNDARY: &str = "early-form";

/// The operation, the method and the target with the query that selects the operation. POST object is a form of its own.
const REQUESTS: &[(&str, &str, &str)] = &[
    ("ListBuckets", "GET", "/"),
    ("CreateBucket", "PUT", "/records"),
    ("HeadBucket", "HEAD", "/records"),
    ("DeleteBucket", "DELETE", "/records"),
    ("ListObjects", "GET", "/records"),
    ("ListObjectsV2", "GET", "/records?list-type=2"),
    ("ListObjectVersions", "GET", "/records?versions"),
    ("ListMultipartUploads", "GET", "/records?uploads"),
    ("GetBucketLocation", "GET", "/records?location"),
    ("GetBucketPolicy", "GET", "/records?policy"),
    ("PutBucketPolicy", "PUT", "/records?policy"),
    ("DeleteBucketPolicy", "DELETE", "/records?policy"),
    ("GetBucketPolicyStatus", "GET", "/records?policyStatus"),
    ("GetBucketLifecycleConfiguration", "GET", "/records?lifecycle"),
    ("PutBucketLifecycleConfiguration", "PUT", "/records?lifecycle"),
    ("DeleteBucketLifecycle", "DELETE", "/records?lifecycle"),
    ("GetBucketEncryption", "GET", "/records?encryption"),
    ("PutBucketEncryption", "PUT", "/records?encryption"),
    ("DeleteBucketEncryption", "DELETE", "/records?encryption"),
    ("GetObjectLockConfiguration", "GET", "/records?object-lock"),
    ("PutObjectLockConfiguration", "PUT", "/records?object-lock"),
    ("GetBucketReplication", "GET", "/records?replication"),
    ("PutBucketReplication", "PUT", "/records?replication"),
    ("DeleteBucketReplication", "DELETE", "/records?replication"),
    ("GetBucketVersioning", "GET", "/records?versioning"),
    ("PutBucketVersioning", "PUT", "/records?versioning"),
    ("GetBucketNotificationConfiguration", "GET", "/records?notification"),
    ("PutBucketNotificationConfiguration", "PUT", "/records?notification"),
    ("GetBucketTagging", "GET", "/records?tagging"),
    ("PutBucketTagging", "PUT", "/records?tagging"),
    ("DeleteBucketTagging", "DELETE", "/records?tagging"),
    ("GetBucketCors", "GET", "/records?cors"),
    ("PutBucketCors", "PUT", "/records?cors"),
    ("DeleteBucketCors", "DELETE", "/records?cors"),
    ("GetBucketAcl", "GET", "/records?acl"),
    ("PutBucketAcl", "PUT", "/records?acl"),
    ("GetBucketWebsite", "GET", "/records?website"),
    ("GetBucketAccelerateConfiguration", "GET", "/records?accelerate"),
    ("GetBucketRequestPayment", "GET", "/records?requestPayment"),
    ("GetBucketLogging", "GET", "/records?logging"),
    ("DeleteObjects", "POST", "/records?delete"),
    ("PutObject", "PUT", "/records/archive"),
    ("GetObject", "GET", "/records/archive"),
    ("HeadObject", "HEAD", "/records/archive"),
    ("DeleteObject", "DELETE", "/records/archive"),
    ("CopyObject", "PUT", "/records/archive"),
    ("GetObjectAttributes", "GET", "/records/archive?attributes"),
    ("SelectObjectContent", "POST", "/records/archive?select&select-type=2"),
    ("RestoreObject", "POST", "/records/archive?restore"),
    ("CreateMultipartUpload", "POST", "/records/archive?uploads"),
    ("UploadPart", "PUT", "/records/archive?partNumber=1&uploadId=upload"),
    ("UploadPartCopy", "PUT", "/records/archive?partNumber=1&uploadId=upload"),
    ("ListParts", "GET", "/records/archive?uploadId=upload"),
    ("CompleteMultipartUpload", "POST", "/records/archive?uploadId=upload"),
    ("AbortMultipartUpload", "DELETE", "/records/archive?uploadId=upload"),
    ("GetObjectTagging", "GET", "/records/archive?tagging"),
    ("PutObjectTagging", "PUT", "/records/archive?tagging"),
    ("DeleteObjectTagging", "DELETE", "/records/archive?tagging"),
    ("GetObjectRetention", "GET", "/records/archive?retention"),
    ("PutObjectRetention", "PUT", "/records/archive?retention"),
    ("GetObjectLegalHold", "GET", "/records/archive?legal-hold"),
    ("PutObjectLegalHold", "PUT", "/records/archive?legal-hold"),
    ("GetObjectAcl", "GET", "/records/archive?acl"),
    ("PutObjectAcl", "PUT", "/records/archive?acl"),
];

thread_local! {
    /// The panics raised on this thread: the runtime of a test polls its requests on the thread of the test.
    static PANICS: Cell<usize> = const { Cell::new(0) };
}

fn count_panics() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICS.set(PANICS.get() + 1);
            previous(info);
        }));
    });
}

struct Answer {
    status: StatusCode,
    body: String,
    panics: usize,
}

/// A server that listens and has no object layer yet: the services that authorize a request are installed before the
/// listener starts.
fn starting_server() -> (&'static AppState, Stack) {
    count_panics();
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    *state.iam.active_cred.write() = auth::create_credentials("test-root", "test-root-secret").unwrap();
    state.iam.iam_sys.svc_set(Some(new_iam_handle(AuthCtx::of(state))));
    *state.buckets.bucket_metadata_sys.write() = Some(Arc::new(new_bucket_metadata_sys(state)));
    *state.buckets.policy_sys.write() = Some(Arc::new(new_policy_sys_over(&state.buckets.bucket_metadata_sys)));
    (state, stack::build(state, crate::front::service(state)))
}

async fn answer(stack: &Stack, request: http::Request<Body>) -> Answer {
    PANICS.set(0);
    let response = stack.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 1 << 16).await.unwrap();
    Answer { status, body: String::from_utf8_lossy(&body).into_owned(), panics: PANICS.get() }
}

/// The request of one row of `REQUESTS`, signed by the root user or anonymous.
fn request(state: &AppState, (op, method, target): (&str, &str, &str), signed: bool) -> http::Request<Body> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let pair = |part: &str| {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        (name.to_string(), value.to_string())
    };
    let mut headers = vec![("x-amz-content-sha256".to_string(), "UNSIGNED-PAYLOAD".to_string())];
    if matches!(op, "CopyObject" | "UploadPartCopy") {
        headers.push(("x-amz-copy-source".to_string(), "/records/source".to_string()));
    }
    let query = query.split('&').filter(|part| !part.is_empty()).map(pair).collect();
    let mut sign = SignRequest { method: method.into(), host: HOST.into(), path: path.into(), query, headers };
    if signed {
        let root = state.iam.active_cred.read().clone();
        let params = SignParams::new(&root.access_key, &root.secret_key, "", "us-east-1");
        sign_v4(&mut sign, &params, "UNSIGNED-PAYLOAD", Timestamp::now());
    }
    let mut request = http::Request::builder().method(method).uri(target).header("host", HOST);
    for (name, value) in sign.headers {
        request = request.header(name, value);
    }
    if matches!(method, "PUT" | "POST") {
        request = request.header("content-length", 0);
    }
    request.body(Body::empty()).unwrap()
}

/// What is wrong with the answer to an operation that needs the storage, and with its record in the statistics (which
/// name the operation the request was taken for).
fn faults(state: &AppState, (op, method): (&str, &str), answer: &Answer) -> Vec<String> {
    let mut faults = Vec::new();
    let named = answer.body.contains("<Code>XS3liteServerNotInitialized</Code>")
        && answer.body.contains("Server not initialized yet, please try again.");
    if answer.status != StatusCode::SERVICE_UNAVAILABLE || (method != "HEAD" && !named) {
        faults.push(format!("{op}: answered {} {}", answer.status, answer.body));
    }
    if answer.panics != 0 {
        faults.push(format!("{op}: {} panic(s)", answer.panics));
    }
    let stats = state.tele.http_stats.to_server_http_stats(false);
    if !stats.total_s3_requests.api_stats.contains_key(api_name(op)) {
        faults.push(format!("{op}: not counted as this operation"));
    }
    faults
}

#[tokio::test]
async fn every_operation_before_the_object_layer_is_not_initialized_and_none_panics() {
    let (state, stack) = starting_server();
    let mut wrong = Vec::new();
    for &row in REQUESTS {
        for signed in [true, false] {
            let reply = answer(&stack, request(state, row, signed)).await;
            let found = faults(state, (row.0, row.1), &reply);
            wrong.extend(found.into_iter().map(|fault| format!("{fault} (signed: {signed})")));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A browser form signed by the root user, as `POST object` takes it.
fn form(state: &AppState) -> http::Request<Body> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use hmac::{Hmac, KeyInit, Mac};

    let root = state.iam.active_cred.read().clone();
    let now = Timestamp::now();
    let (time, day) = (now.format("%Y%m%dT%H%M%SZ").to_string(), now.format("%Y%m%d").to_string());
    let expiry = Timestamp::from_unix(now.unix() + 600, 0).unwrap().format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
    let scope = format!("{}/{day}/us-east-1/s3/aws4_request", root.access_key);
    let policy = STANDARD.encode(format!(
        r#"{{"expiration":"{expiry}","conditions":[{{"bucket":"records"}},{{"key":"document"}},
        {{"x-amz-algorithm":"AWS4-HMAC-SHA256"}},{{"x-amz-credential":"{scope}"}},{{"x-amz-date":"{time}"}}]}}"#
    ));
    let mut key = format!("AWS4{}", root.secret_key).into_bytes();
    for value in [day.as_str(), "us-east-1", "s3", "aws4_request", policy.as_str()] {
        let mut mac = Hmac::<sha2::Sha256>::new_from_slice(&key).unwrap();
        mac.update(value.as_bytes());
        key = mac.finalize().into_bytes().to_vec();
    }
    let signature = hex::encode(key);
    let fields = [
        ("key", "document"), ("x-amz-algorithm", "AWS4-HMAC-SHA256"), ("x-amz-credential", scope.as_str()),
        ("x-amz-date", time.as_str()), ("policy", policy.as_str()), ("x-amz-signature", signature.as_str()),
    ];
    form_request(&fields)
}

fn form_request(fields: &[(&str, &str)]) -> http::Request<Body> {
    let mut body = String::new();
    for (name, value) in fields {
        body.push_str(&format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"));
    }
    body.push_str(&format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\n"));
    body.push_str(&format!("Content-Type: text/plain\r\n\r\nbrowser upload\r\n--{BOUNDARY}--\r\n"));
    http::Request::post("/records")
        .header("host", HOST)
        .header("content-type", format!("multipart/form-data; boundary={BOUNDARY}"))
        .header("content-length", body.len())
        .body(Body::from(body))
        .unwrap()
}

#[tokio::test]
async fn a_browser_form_before_the_object_layer_is_not_initialized_and_does_not_panic() {
    let (state, stack) = starting_server();
    let reply = answer(&stack, form(state)).await;
    let wrong = faults(state, ("PostObject", "POST"), &reply);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn a_form_for_the_wrong_region_before_the_object_layer_is_still_not_initialized() {
    let (state, stack) = starting_server();
    state.cells.cfg.site.write().region = "eu-west-1".into();
    let reply = answer(&stack, form(state)).await;
    let wrong = faults(state, ("PostObject", "POST"), &reply);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The original server answers these two without its storage.
#[tokio::test]
async fn deleting_a_bucket_website_and_an_unimplemented_operation_need_no_object_layer() {
    let (state, stack) = starting_server();
    let website = answer(&stack, request(state, ("DeleteBucketWebsite", "DELETE", "/records?website"), true)).await;
    let torrent = answer(&stack, request(state, ("GetObjectTorrent", "GET", "/records/archive?torrent"), true)).await;

    assert!(website.status.is_success(), "{} {}", website.status, website.body);
    assert_eq!(torrent.status, StatusCode::NOT_IMPLEMENTED, "{}", torrent.body);
    assert_eq!((website.panics, torrent.panics), (0, 0));
}

#[test]
fn the_requests_of_these_tests_name_every_operation_that_is_served() {
    let served: BTreeSet<&str> = PLAIN_ACTIONS
        .iter()
        .map(|(op, _)| *op)
        .chain(SELF_AUTHORIZING)
        .chain(["ListBuckets", "PostObject"])
        .filter(|op| *op != "DeleteBucketWebsite")
        .collect();
    let asked: BTreeSet<&str> = REQUESTS.iter().map(|(op, ..)| *op).chain(["PostObject"]).collect();

    assert_eq!(asked, served);
}
