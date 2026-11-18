//! The request checks of the old middleware chain (`setRequestLimitMiddleware`, `setRequestValidityMiddleware`) for the
//! requests the front serves: reserved metadata, header sizes, a malformed host, `.`/`..` path components in the path and
//! the query values, more than one authentication type, SSE-C over a connection without TLS. The date and clock-skew check
//! of `setAuthMiddleware`, the bucket-name validation and the key length are done by s3s (see `s3conf`).
use crate::call::{Call, SharedCall};
use crate::errdoc;
use axum::extract::{Extension, Request};
use axum::middleware::Next;
use axum::response::Response;
use s3lite_kernel::domain::kernel::net::parse_host;
use s3lite_kernel::domain::kernel::objnames::has_bad_path_component;
use s3lite_services::cmd::{strings_has_prefix_fold, USER_METADATA_KEY_PREFIXES, VALID_SSE_REPLICATION_HEADERS, ReqHead};
use s3lite_services::internal::crypto::{self, Type as _};
use s3lite_services::internal::http as xhttp;
use s3lite_types::reloc::api_errors::{
    APIErrorCode, ERR_INSECURE_SSE_CUSTOMER_REQUEST, ERR_INVALID_REQUEST, ERR_INVALID_RESOURCE_NAME, ERR_METADATA_TOO_LARGE,
    ERR_UNSUPPORTED_METADATA,
};
use s3lite_types::reloc::reserved::{has_internal_prefix, to_logical};
use std::sync::atomic::Ordering;

/// Maximum size of the HTTP headers and of the user-defined metadata (AWS: 8 KiB and 2 KiB).
const MAX_HEADER_SIZE: usize = 8 * 1024;
const MAX_USER_DATA_SIZE: usize = 2 * 1024;

/// Which counter of the HTTP statistics a refused request is added to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Counter {
    None,
    Invalid,
    Header,
}

/// A refused request: the API error, a note for the message and the statistics counter.
pub(crate) struct Reject {
    pub code: APIErrorCode,
    pub note: Option<String>,
    pub counter: Counter,
}

impl Reject {
    fn of(code: APIErrorCode, counter: Counter) -> Reject {
        Reject { code, note: None, counter }
    }

    fn noted(code: APIErrorCode, note: String) -> Reject {
        Reject { code, note: Some(note), counter: Counter::Invalid }
    }
}

/// The middleware: a refused request is answered with its error document and counted in the statistics.
pub(crate) async fn guard(Extension(call): Extension<SharedCall>, req: Request, next: Next) -> Response {
    match check(&call) {
        Ok(()) => next.run(req).await,
        Err(reject) => {
            count(&call, &reject);
            errdoc::reply(&call, reject.code, reject.note.as_deref())
        }
    }
}

fn count(call: &Call, reject: &Reject) {
    let stats = &call.state.tele.http_stats;
    match reject.counter {
        Counter::None => {}
        Counter::Invalid => {
            stats.rejected_requests_invalid.fetch_add(1, Ordering::SeqCst);
        }
        Counter::Header => {
            stats.rejected_requests_header.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Runs the checks in the order of the old chain; the first failure refuses the request.
pub(crate) fn check(call: &Call) -> Result<(), Reject> {
    let head = &*call.head;
    parsable_url(head)?;
    reserved_metadata(head)?;
    header_size(head)?;
    host(call)?;
    path_components(head)?;
    multiple_auth(head)?;
    insecure_ssec(call)
}

/// Keys of the reserved metadata prefix are the server's own: a client must not set them (the SSE replication headers of an
/// upstream peer name the other spelling and are the one exception; the old check let one of them excuse every other header
/// of the request, this one only excuses itself).
fn reserved_metadata(head: &ReqHead) -> Result<(), Reject> {
    let reserved = |key: &String| !VALID_SSE_REPLICATION_HEADERS.contains_key(&*to_logical(key)) && has_internal_prefix(key);
    if head.headers.keys().any(|key| reserved(&xhttp::hdr::canonical_key(key.as_str()))) {
        return Err(Reject::of(ERR_UNSUPPORTED_METADATA, Counter::None));
    }
    Ok(())
}

/// A request line the URL parser refused has no path in the head: it is not served (the key s3s would read from it is
/// not the one the checks below look at).
fn parsable_url(head: &ReqHead) -> Result<(), Reject> {
    if head.url.path.is_empty() {
        return Err(Reject::noted(ERR_INVALID_REQUEST, "the request URL is not valid".to_string()));
    }
    Ok(())
}

/// Headers larger than 8 KiB in all, user-defined metadata larger than 2 KiB.
fn header_size(head: &ReqHead) -> Result<(), Reject> {
    let (mut size, mut user) = (0usize, 0usize);
    for key in head.headers.keys() {
        let key = key.as_str();
        let length = key.len() + head.headers.get_all(key).iter().map(|header_value| header_value.len()).sum::<usize>();
        size += length;
        if USER_METADATA_KEY_PREFIXES.iter().any(|prefix| strings_has_prefix_fold(key, prefix)) {
            user += length;
        }
        if user > MAX_USER_DATA_SIZE || size > MAX_HEADER_SIZE {
            return Err(Reject::of(ERR_METADATA_TOO_LARGE, Counter::Header));
        }
    }
    Ok(())
}

/// A host that does not parse (an empty one passes in a CI/CD test deployment).
fn host(call: &Call) -> Result<(), Reject> {
    let host = call.head.host.trim();
    if host.is_empty() && call.state.rt.is_cicd.load(Ordering::SeqCst) {
        return Ok(());
    }
    parse_host(host).map(|_| ()).map_err(|error| Reject::noted(ERR_INVALID_REQUEST, error.to_string()))
}

/// `.` and `..` components in the path and in the values of the query (a delimiter may be `.` or `..`).
fn path_components(head: &ReqHead) -> Result<(), Reject> {
    let bad_query = head.form().iter().any(|(k, values)| k != "delimiter" && values.iter().any(|value| has_bad_path_component(value)));
    if has_bad_path_component(&head.url.path) || bad_query {
        return Err(Reject::of(ERR_INVALID_RESOURCE_NAME, Counter::Invalid));
    }
    Ok(())
}

/// Two authentication types in one request (an Authorization header and a presigned query, say).
fn multiple_auth(head: &ReqHead) -> Result<(), Reject> {
    let authorization = head.value("Authorization");
    let v4 = authorization.starts_with("AWS4-HMAC-SHA256");
    let form_post = head.method == "POST" && head.value("Content-Type").to_ascii_lowercase().starts_with("multipart/form-data");
    let kinds = [
        !v4 && authorization.starts_with("AWS"),
        head.form().contains_key("AWSAccessKeyId"),
        v4,
        head.form().contains_key("X-Amz-Credential"),
        authorization.starts_with("Bearer"),
        form_post,
    ];
    if kinds.iter().filter(|present| **present).count() > 1 {
        let note = "request has multiple authentication types, please use one".to_string();
        return Err(Reject::noted(ERR_INVALID_REQUEST, note));
    }
    Ok(())
}

/// SSE-C keys travel in headers: a connection without TLS must not carry them.
fn insecure_ssec(call: &Call) -> Result<(), Reject> {
    let header = &call.head.headers;
    let requested = crypto::SSEC.is_requested(header) || crypto::SSE_COPY.is_requested(header);
    if requested && !call.state.rt.is_tls.load(Ordering::SeqCst) {
        return Err(Reject::of(ERR_INSECURE_SSE_CUSTOMER_REQUEST, Counter::None));
    }
    Ok(())
}
