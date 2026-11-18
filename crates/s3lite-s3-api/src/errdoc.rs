//! Error documents of the layers around s3s: the replies the front itself gives (a rejected request, a throttled one, a
//! panic) and the request id, resource and host id that s3s leaves out of the documents it writes (it has no notion of a
//! request id: a protocol-level error such as a bad signature carries no `RequestId`, see the spec node "W11 s3s: request id").
use crate::call::Call;
use axum::body::Body;
use axum::response::Response;
use http::{header, HeaderValue, StatusCode};
use hyper::body::Body as _;
use s3lite_services::cmd::ErrorCodeMapExt;
use s3lite_types::reloc::api_errors::{ERROR_CODES, APIErrorCode};

/// Error documents are small; a body that may be larger is not one of s3s (and is left alone).
const DOCUMENT_LIMIT: u64 = 64 << 10;

/// The reply for an API error code of the table: the S3 error document, with the request id of the call.
pub(crate) fn reply(call: &Call, code: APIErrorCode, note: Option<&str>) -> Response {
    code_document(code, note, &identity(call, ""))
}

/// The reply for an API error code without the identity of a call (the envelope adds it).
pub(crate) fn of_code(code: APIErrorCode) -> Response {
    code_document(code, None, "")
}

fn code_document(code: APIErrorCode, note: Option<&str>, identity: &str) -> Response {
    let error = ERROR_CODES.to_api_err(code);
    let message = match note {
        Some(note) => format!("{} ({note})", error.description),
        None => error.description.clone(),
    };
    let status = StatusCode::from_u16(error.http_status_code as u16).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    xml_response(status, &error.code, &message, identity)
}

fn xml_response(status: StatusCode, code: &str, message: &str, identity: &str) -> Response {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>{}</Code><Message>{}</Message>{identity}</Error>",
        escape(code),
        escape(message),
    );
    let mut resp = Response::new(Body::from(body));
    *resp.status_mut() = status;
    resp.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/xml"));
    resp
}

/// The `Resource`, `RequestId` and `HostId` elements a document of the call lacks.
fn identity(call: &Call, have: &str) -> String {
    let host_id = call.state.rt.local_node_name_hex.read().clone();
    identity_elements(have, (&call.head.url.path, &call.id, &host_id))
}

/// The elements for resource, request id and host id (an empty host id is left out) that the document `have` does not
/// carry yet.
fn identity_elements(have: &str, (resource, request_id, host_id): (&str, &str, &str)) -> String {
    let mut out = String::new();
    for (tag, value) in [("Resource", resource), ("RequestId", request_id), ("HostId", host_id)] {
        if !value.is_empty() && !have.contains(&format!("<{tag}>")) {
            out.push_str(&format!("<{tag}>{}</{tag}>", escape(value)));
        }
    }
    out
}

/// The document with `extra` before its closing tag.
fn insert_before_end(text: &str, extra: &str) -> String {
    match text.rfind("</Error>") {
        Some(end) => format!("{}{extra}{}", &text[..end], &text[end..]),
        None => text.to_string(),
    }
}

/// A reply of s3s that is an error document gets the request id, the resource and the host id it lacks.
pub(crate) async fn complete(call: &Call, resp: Response) -> Response {
    if !is_document(&resp) {
        return resp;
    }
    let (mut parts, body) = resp.into_parts();
    let bytes = axum::body::to_bytes(body, DOCUMENT_LIMIT as usize).await.unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let patched = insert_before_end(&text, &identity(call, &text));
    parts.headers.insert(header::CONTENT_LENGTH, HeaderValue::from(patched.len()));
    Response::from_parts(parts, Body::from(patched))
}

/// An in-memory XML body of an error status (what s3s writes for an error).
fn is_document(resp: &Response) -> bool {
    let xml = resp.headers().get(header::CONTENT_TYPE).and_then(|header_value| header_value.to_str().ok()).is_some_and(|header_value| header_value.contains("xml"));
    xml && resp.status().as_u16() >= 400 && resp.body().size_hint().exact().is_some_and(|n| n > 0 && n <= DOCUMENT_LIMIT)
}

/// The text as XML character data: the markup characters escaped, the control characters XML 1.0 cannot carry dropped (a
/// path of a request may hold any byte).
fn escape(text: &str) -> String {
    let allowed = |character: &char| !character.is_control() || matches!(character, '\t' | '\n' | '\r');
    let clean: String = text.chars().filter(allowed).collect();
    clean.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identity_of_a_document_is_added_once() {
        let doc = "<Error><Code>AccessDenied</Code><Message>no</Message></Error>";
        let extra = identity_elements(doc, ("/b/k", "17", "node"));
        let patched = insert_before_end(doc, &extra);
        assert_eq!(
            patched,
            "<Error><Code>AccessDenied</Code><Message>no</Message><Resource>/b/k</Resource><RequestId>17</RequestId><HostId>node</HostId></Error>"
        );
        assert_eq!(identity_elements(&patched, ("/b/k", "18", "node")), "", "a document that has them keeps them");
    }

    #[test]
    fn an_empty_host_id_and_a_text_that_is_no_document() {
        assert_eq!(identity_elements("", ("", "9", "")), "<RequestId>9</RequestId>");
        assert_eq!(insert_before_end("plain", "<RequestId>1</RequestId>"), "plain");
    }

    #[test]
    fn a_control_character_of_a_path_is_dropped() {
        assert_eq!(escape("/b/\u{1}k\u{7f}"), "/b/k");
        assert_eq!(escape("a\tb"), "a\tb");
    }

    #[test]
    fn markup_in_a_message_is_escaped() {
        let response = xml_response(StatusCode::BAD_REQUEST, "InvalidRequest", "a <b> & \"c\"", "");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(response.headers().get(header::CONTENT_TYPE).unwrap(), "application/xml");
        assert_eq!(escape("a <b> & \"c\""), "a &lt;b&gt; &amp; &quot;c&quot;");
    }
}
