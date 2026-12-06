use crate::vendor_names;
use s3lite_time::Timestamp;
use crate::base::Result;
use std::time::Duration;
use crate::pkg::s3utils;
use crate::{signer, xml};
use crate::signer::SignRequest;
use crate::types::{
    ErrorResponse, to_error_response,
};
use crate::request::signing::Signing;
use crate::request::body_chunk::BodyChunk;
use crate::request::ReqMeta;

// ---------------------------------------------------------------------------------------------
// The HTTP stack of a client (Go: the `Transport` of `s3c.Options`).

pub(in super::super) fn new_http_client() -> Result<reqwest::Client> {
    http_client_builder().build().map_err(anyhow::Error::new)
}

/// Same HTTP stack with an overall request timeout (credential providers, which have no client options).
pub(in super::super) fn new_http_client_with_timeout(timeout: Duration) -> Result<reqwest::Client> {
    http_client_builder().timeout(timeout).build().map_err(anyhow::Error::new)
}

fn http_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(16)
}

/// Signs a request of a credentialed client with signature V4.
pub(super) fn sign_request(request: &mut SignRequest, sg: &Signing<'_>, payload_hash: &str) {
    request.set_header("X-Amz-Content-Sha256", payload_hash);
    signer::sign_v4_with(request, &sg.params(), "s3", payload_hash, Timestamp::now());
}

/// aws-chunked framing: the body is sent as `aws-chunked` (after an existing Content-Encoding) with its decoded length.
pub(super) fn set_chunked_headers(metadata: &mut ReqMeta, size: i64) {
    let enc = match metadata.headers.iter().position(|(k, _)| k.eq_ignore_ascii_case("content-encoding")) {
        Some(i) => format!("aws-chunked,{}", metadata.headers.remove(i).1),
        None => "aws-chunked".to_string(),
    };
    metadata.headers.push(("Content-Encoding".to_string(), enc));
    metadata.headers.push(("X-Amz-Decoded-Content-Length".to_string(), size.to_string()));
}

/// The reader ended after `total` of the announced bytes (`size`, bucket, key): tells the sender and returns the error.
pub(super) async fn report_eof(sender: &tokio::sync::mpsc::Sender<BodyChunk>, (size, bucket, object): (i64, &str, &str), total: i64) -> anyhow::Error {
    let error = err_unexpected_eof(total, size, bucket, object);
    let _ = sender.send(Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, error.message.clone()))).await;
    anyhow::Error::new(error)
}

// ---- error responses --------------------------------------------------------------------

/// A header value as text ("" when absent or not text).
pub(in super::super) fn header_str(headers: &reqwest::header::HeaderMap, key: &str) -> String {
    headers.get(key).and_then(|value| value.to_str().ok()).unwrap_or("").to_string()
}

pub(in super::super) fn resp_to_error(status: u16, headers: &reqwest::header::HeaderMap, body: &[u8], bucket: &str, object: &str) -> ErrorResponse {
    let mut err_resp = ErrorResponse { status_code: status as i32, server: header_str(headers, "server"), ..Default::default() };
    if !fill_from_xml(&mut err_resp, body) {
        fill_from_status(&mut err_resp, status, body, bucket, object);
    }
    apply_error_headers(&mut err_resp, headers);
    err_resp
}

/// Takes the fields of an S3 `<Error>` document; false when the body is not one.
fn fill_from_xml(err_resp: &mut ErrorResponse, body: &[u8]) -> bool {
    let Ok(n) = xml::parse(body) else {
        return false;
    };
    if n.name != "Error" {
        return false;
    }
    err_resp.code = n.text_of("Code");
    err_resp.message = n.text_of("Message");
    err_resp.bucket_name = n.text_of("BucketName");
    err_resp.key = n.text_of("Key");
    err_resp.request_id = n.text_of("RequestId");
    err_resp.host_id = n.text_of("HostId");
    err_resp.region = n.text_of("Region");
    true
}

/// Error of a response without an S3 error document, derived from its HTTP status.
fn fill_from_status(err_resp: &mut ErrorResponse, status: u16, body: &[u8], bucket: &str, object: &str) {
    // (code, message, whether the error names the object key)
    let (code, message, with_key) = match status {
        404 if object == "" => ("NoSuchBucket", "The specified bucket does not exist.", false),
        404 => ("NoSuchKey", "The specified key does not exist.", true),
        403 => ("AccessDenied", "Access Denied.", true),
        409 => ("Conflict", "Bucket not empty.", false),
        412 => ("PreconditionFailed", "At least one of the pre-conditions you specified did not hold", true),
        405 => ("MethodNotAllowed", "The specified method is not allowed against this resource.", true),
        _ => return fill_from_reason(err_resp, status, body, bucket),
    };
    err_resp.code = code.into();
    err_resp.message = message.into();
    err_resp.bucket_name = bucket.to_string();
    if with_key {
        err_resp.key = object.to_string();
    }
}

/// Any other status: the HTTP reason is the code, the (cut) body is the message.
fn fill_from_reason(err_resp: &mut ErrorResponse, status: u16, body: &[u8], bucket: &str) {
    let reason = reqwest::StatusCode::from_u16(status).ok().map(|code| format!("{} {}", status, code.canonical_reason().unwrap_or(""))).unwrap_or_else(|| status.to_string());
    err_resp.message = if body.is_empty() { reason.trim().to_string() } else { cut_body(body) };
    err_resp.code = reason.trim().to_string();
    err_resp.bucket_name = bucket.to_string();
}

/// The body as text, cut to about 1 KiB.
fn cut_body(body: &[u8]) -> String {
    let message = String::from_utf8_lossy(body).to_string();
    if message.len() <= 1024 {
        return message;
    }
    let end = message.char_indices().take_while(|(i, _)| *i < 1024).last().map(|(i, character)| i + character.len_utf8()).unwrap_or(0);
    format!("{}...", &message[..end])
}

/// Fills what the error document left empty from the response headers (and the S3.lite error headers).
fn apply_error_headers(err_resp: &mut ErrorResponse, headers: &reqwest::header::HeaderMap) {
    let code = header_str(headers, vendor_names::ERROR_CODE.get());
    if code != "" {
        err_resp.code = code;
    }
    let desc = header_str(headers, vendor_names::ERROR_DESC.get());
    if desc != "" {
        err_resp.message = desc.trim_matches('"').to_string();
    }
    if err_resp.request_id == "" {
        err_resp.request_id = header_str(headers, "x-amz-request-id");
    }
    if err_resp.host_id == "" {
        err_resp.host_id = header_str(headers, "x-amz-id-2");
    }
    if err_resp.region == "" {
        err_resp.region = header_str(headers, "x-amz-bucket-region");
    }
    if err_resp.code == "InvalidRegion" && err_resp.region != "" {
        err_resp.message = format!("Region does not match, expecting region '{}'.", err_resp.region);
    }
}

// ---------------------------------------------------------------------------------------------
// retry helpers (retry.go)

pub(in super::super) fn is_http_status_retryable(status: u16) -> bool {
    matches!(status, 408 | 429 | 499 | 500 | 502 | 503 | 504 | 520)
}

pub(in super::super) fn is_s3_code_retryable(code: &str) -> bool {
    matches!(
        code,
        "RequestError" | "RequestTimeout" | "Throttling" | "ThrottlingException" | "RequestLimitExceeded" | "RequestThrottled" | "InternalError" | "ExpiredToken" | "ExpiredTokenException" | "SlowDown"
    )
}

pub(in super::super) fn is_request_error_retryable(err: &anyhow::Error) -> bool {
    let message = format!("{err:#}").to_lowercase();
    if message.contains("context canceled") || message.contains("deadline exceeded") {
        return false;
    }
    if to_error_response(err).code != "" {
        return false;
    }
    for cause in err.chain() {
        if let Some(re) = s3lite_errkit::find::<_, reqwest::Error>(&cause) {
            if re.is_timeout() {
                return true;
            }
            if re.is_builder() {
                return false;
            }
        }
        if let Some(ioe) = s3lite_errkit::find::<_, std::io::Error>(&cause) {
            use std::io::ErrorKind::*;
            match ioe.kind() {
                ConnectionRefused | AddrNotAvailable | NotConnected => return false,
                TimedOut | ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof => return true,
                _ => {}
            }
        }
    }
    message.contains("connection closed") || message.contains("connection reset") || message.contains("unexpected eof") || message.contains("broken pipe") || message.contains("timed out") || message.contains("tls handshake timeout")
}

/// Exponential back-off with jitter: unit 200ms, cap 1s.
pub(in super::super) async fn retry_sleep(attempt: i32) {
    use rand::RngExt;
    let unit = Duration::from_millis(200);
    let cap = Duration::from_secs(1);
    let exp = std::cmp::min(attempt.max(1) - 1, 10) as u32;
    let mut sleep = unit.saturating_mul(1u32 << exp);
    if sleep > cap {
        sleep = cap;
    }
    let jitter: f64 = rand::rng().random_range(0.0..1.0);
    let sleep = sleep.mul_f64(1.0 - jitter * 1.0 * 0.5);
    tokio::time::sleep(sleep).await;
}

// ---------------------------------------------------------------------------------------------
// misc helpers

pub(in super::super) fn percent_decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text).decode_utf8_lossy().to_string()
}

pub(in super::super) fn err_unexpected_eof(total_read: i64, total_size: i64, bucket_name: &str, object_name: &str) -> ErrorResponse {
    ErrorResponse {
        status_code: 400,
        code: "UnexpectedEOF".to_string(),
        message: format!("Data read {total_read} is not equal to the size {total_size} of the input Reader."),
        bucket_name: bucket_name.to_string(),
        key: object_name.to_string(),
        ..Default::default()
    }
}

pub(in super::super) fn err_invalid_argument(msg: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { status_code: 400, code: "InvalidArgument".to_string(), message: msg.to_string(), request_id: "s3.lite".to_string(), ..Default::default() })
}

pub(in super::super) fn err_invalid_bucket_name(msg: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { status_code: 400, code: "InvalidBucketName".to_string(), message: msg.to_string(), request_id: "s3.lite".to_string(), ..Default::default() })
}

pub(in super::super) fn err_invalid_object_name(msg: &str) -> anyhow::Error {
    anyhow::Error::new(ErrorResponse { status_code: 404, code: "NoSuchKey".to_string(), message: msg.to_string(), request_id: "s3.lite".to_string(), ..Default::default() })
}

pub(in super::super) fn check_bucket(bucket: &str) -> Result<()> {
    s3utils::check_valid_bucket_name(bucket).map_err(|error| err_invalid_bucket_name(&error.to_string()))
}

pub(in super::super) fn check_object(object: &str) -> Result<()> {
    s3utils::check_valid_object_name(object).map_err(|error| err_invalid_object_name(&error.to_string()))
}

pub(in super::super) fn trim_etag(etag: &str) -> String {
    etag.trim_matches('"').to_string()
}
