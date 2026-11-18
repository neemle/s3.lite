//! The path guard of the internode surfaces: the requests carry volume and file names in the path and the query, and
//! none of them may climb out of the drive.
use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use percent_encoding::percent_decode_str;
use s3lite_kernel::domain::kernel::objnames::has_bad_path_component;

fn is_bad(req: &Request) -> bool {
    let path = percent_decode_str(req.uri().path()).decode_utf8_lossy();
    if has_bad_path_component(&path) {
        return true;
    }
    let query = req.uri().query().unwrap_or_default();
    // delimiters are allowed to have `.` or `..`
    url::form_urlencoded::parse(query.as_bytes()).any(|(k, value)| k != "delimiter" && has_bad_path_component(&value))
}

/// Rejects a request whose path or query value has a bad path component (`.` or `..`).
pub async fn bad_path_layer(req: Request, next: Next) -> Response {
    if is_bad(&req) {
        return (StatusCode::BAD_REQUEST, "invalid resource name").into_response();
    }
    next.run(req).await
}
