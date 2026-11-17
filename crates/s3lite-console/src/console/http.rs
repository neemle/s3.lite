//! Small HTTP helpers of the console adapter: response builders, query/cookie parsing.
use super::backend::BackendError;
use bytes::Bytes;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, Full};
use hyper::header::{HeaderMap, HeaderValue, CONTENT_TYPE};
use hyper::StatusCode;
use std::collections::HashMap;

pub type Body = UnsyncBoxBody<Bytes, std::io::Error>;
pub type Resp = hyper::Response<Body>;
pub type Req = hyper::Request<hyper::body::Incoming>;
/// ApiResult is what an endpoint handler returns: the response or the error to render as `ApiError`.
pub type ApiResult = Result<Resp, BackendError>;

/// SESSION_COOKIE is the cookie that carries the console session token (same name as s3.lite Console).
pub const SESSION_COOKIE: &str = "token";

pub fn full_body(data: impl Into<Bytes>) -> Body {
    Full::new(data.into()).map_err(|never| match never {}).boxed_unsync()
}

fn builder(status: u16) -> hyper::http::response::Builder {
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    hyper::Response::builder()
        .status(code)
        .header("X-Content-Type-Options", "nosniff")
        .header("X-Frame-Options", "DENY")
        .header("Referrer-Policy", "strict-origin-when-cross-origin")
        .header("X-XSS-Protection", "1; mode=block")
        .header("Server", "s3.lite Console")
}

pub fn with_body(status: u16, content_type: &str, body: Body) -> Resp {
    builder(status)
        .header(CONTENT_TYPE, content_type)
        .body(body)
        .unwrap_or_default_resp()
}

pub fn json(status: u16, value: &serde_json::Value) -> Resp {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    with_body(status, "application/json", full_body(bytes))
}

pub fn empty(status: u16) -> Resp {
    builder(status).body(full_body(Bytes::new())).unwrap_or_default_resp()
}

pub fn text(status: u16, msg: &str) -> Resp {
    with_body(status, "text/plain; charset=utf-8", full_body(msg.to_string()))
}

/// api_error renders the swagger `ApiError` body.
pub fn api_error(err: &BackendError) -> Resp {
    json(
        err.status,
        &serde_json::json!({ "message": err.message, "detailedMessage": err.detail }),
    )
}

/// done renders a handler result.
pub fn done(result: ApiResult) -> Resp {
    result.unwrap_or_else(|e| api_error(&e))
}

pub fn not_implemented(what: &str) -> Resp {
    api_error(&BackendError::new(501, format!("not implemented: {}", what)))
}

/// set_header adds a header to a response, ignoring values that are not valid header bytes.
pub fn set_header(resp: &mut Resp, name: &'static str, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        resp.headers_mut().insert(name, v);
    }
}

/// with_cookie sets the session cookie (empty token with max_age 0 clears it).
pub fn with_cookie(mut resp: Resp, token: &str, max_age_secs: u64) -> Resp {
    let cookie = format!(
        "{}={}; Path=/; Max-Age={}; HttpOnly; SameSite=Lax",
        SESSION_COOKIE, token, max_age_secs
    );
    set_header(&mut resp, "Set-Cookie", &cookie);
    resp
}

trait OrDefaultResp {
    fn unwrap_or_default_resp(self) -> Resp;
}

impl OrDefaultResp for Result<Resp, hyper::http::Error> {
    fn unwrap_or_default_resp(self) -> Resp {
        self.unwrap_or_else(|_| {
            let mut r = hyper::Response::new(full_body(Bytes::new()));
            *r.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
            r
        })
    }
}

/// parse_query decodes the query string into a map (last value wins).
pub fn parse_query(query: Option<&str>) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for (k, v) in url::form_urlencoded::parse(query.unwrap_or("").as_bytes()) {
        m.insert(k.into_owned(), v.into_owned());
    }
    m
}

pub fn query_bool(q: &HashMap<String, String>, name: &str) -> bool {
    matches!(q.get(name).map(std::string::String::as_str), Some("true") | Some("1"))
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all("cookie")
        .iter()
        .flat_map(|h| h.to_str().unwrap_or("").split(';'))
        .filter_map(|part| part.trim().split_once('='))
        .find(|(k, v)| *k == name && !v.is_empty())
        .map(|(_, v)| v.to_string())
}

fn bearer_value(headers: &HeaderMap) -> Option<String> {
    let v = headers.get("authorization")?.to_str().ok()?;
    let token = v.strip_prefix("Bearer ")?.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

/// session_token reads the session token from the cookie or the `Authorization: Bearer` header.
pub fn session_token(headers: &HeaderMap) -> Option<String> {
    cookie_value(headers, SESSION_COOKIE).or_else(|| bearer_value(headers))
}

/// path_segments splits and percent-decodes the path below `base` ("/api/v1").
pub fn path_segments(path: &str, base: &str) -> Vec<String> {
    let rest = path.strip_prefix(base).unwrap_or(path);
    rest.split('/')
        .filter(|s| !s.is_empty())
        .map(|s| percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned())
        .collect()
}

/// read_limited collects a request body, failing with 413 above `limit` bytes.
pub async fn read_limited(body: hyper::body::Incoming, limit: usize) -> Result<Bytes, BackendError> {
    use http_body_util::Limited;
    match Limited::new(body, limit).collect().await {
        Ok(c) => Ok(c.to_bytes()),
        Err(e) if e.to_string().contains("length limit") => Err(BackendError::new(413, "request body too large")),
        Err(e) => Err(BackendError::bad_request(format!("unable to read request body: {}", e))),
    }
}
