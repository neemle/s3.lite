//! Upload forwarding for site replication (`setUploadForwardingMiddleware` of the old chain): the parts, the completion and
//! the abort of a multipart upload that another site of the replication group started go to that site, which holds the upload.
//! The upload id carries the deployment id of the site that created it.
use crate::call::{Call, SharedCall};
use axum::body::Body;
use axum::extract::{Extension, Request};
use axum::middleware::Next;
use axum::response::Response;
use base64::Engine as _;
use http::{HeaderMap, StatusCode};

/// The middleware: a request about a remote upload is answered by the peer that owns it.
pub(crate) async fn forward_uploads(Extension(call): Extension<SharedCall>, req: Request, next: Next) -> Response {
    match remote_site(&call).await {
        Some(site) => forward(&call, req, &site).await,
        None => next.run(req).await,
    }
}

/// The scheme and authority of the peer that owns the upload of the request, none when the upload is local (or the request
/// is not about an upload, or site replication is off).
async fn remote_site(call: &Call) -> Option<(String, String)> {
    let site = &call.state.repl.site_replication_sys;
    if !site.is_enabled() {
        return None;
    }
    let upload = call.head.form().get_value("uploadId");
    let (bucket, object) = call.target();
    if bucket.is_empty() || object.is_empty() || upload.is_empty() {
        return None;
    }
    let deployment = deployment_of(&upload)?;
    let (peer, local) = site.get_peer_for_upload(&deployment).await;
    let endpoint = peer.endpoint_url.as_ref().filter(|_| !local)?;
    let authority = match (endpoint.host_str(), endpoint.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_string(),
        _ => return None,
    };
    Some((endpoint.scheme().to_string(), authority))
}

/// The deployment id an upload id starts with (`base64url("<deployment>.<uuid>")`).
fn deployment_of(upload_id: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(upload_id).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    text.split_once('.').map(|(deployment, _)| deployment.to_string())
}

/// The most a forwarded request carries: a part of 5 GiB and the form of a browser upload. The forwarder buffers the body,
/// as the old chain's did, so what is buffered is bounded (and the throttle has admitted the request).
const BODY_LIMIT: usize = (5 << 30) + (64 << 20);

/// The request as it came (the client signed the host it used: the Host header goes along) sent to the peer; its answer is
/// the answer.
async fn forward(call: &Call, req: Request, site: &(String, String)) -> Response {
    let (parts, body) = req.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, BODY_LIMIT).await else {
        return bad_gateway();
    };
    let target = parts.uri.path_and_query().map(|path_and_query| path_and_query.as_str()).unwrap_or("/");
    let mut out = http::Request::builder().method(parts.method).uri(format!("{}://{}{target}", site.0, site.1));
    let headers = without_hop_headers(parts.headers);
    for (name, value) in &headers {
        out = out.header(name, value); // a repeated header stays repeated
    }
    let (Ok(out), Some(forwarder)) = (out.body(bytes), call.state.infra.forwarder.read().clone()) else {
        return bad_gateway();
    };
    let (head, body) = forwarder.serve_http(out).await.into_parts();
    let mut resp = Response::new(Body::from(body));
    *resp.status_mut() = head.status;
    *resp.headers_mut() = without_hop_headers(head.headers);
    resp
}

/// The headers that describe one connection, not the message (and the length of a body that is sent again with its own).
fn without_hop_headers(mut headers: HeaderMap) -> HeaderMap {
    for name in ["connection", "keep-alive", "proxy-connection", "te", "trailer", "transfer-encoding", "upgrade", "content-length"] {
        headers.remove(name);
    }
    headers
}

fn bad_gateway() -> Response {
    let mut resp = Response::new(Body::empty());
    *resp.status_mut() = StatusCode::BAD_GATEWAY;
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_upload_id_names_the_deployment_that_started_it() {
        let id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("deployment-1.6f1a-uuid");
        assert_eq!(deployment_of(&id).as_deref(), Some("deployment-1"));
    }

    #[test]
    fn an_upload_id_that_is_not_ours_names_no_deployment() {
        assert_eq!(deployment_of("not base64 at all!"), None);
        assert_eq!(deployment_of(&base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("nodots")), None);
    }

    #[test]
    fn hop_by_hop_headers_do_not_travel_back() {
        let mut headers = HeaderMap::new();
        headers.insert("connection", "close".parse().unwrap());
        headers.insert("content-length", "3".parse().unwrap());
        headers.insert("etag", "\"x\"".parse().unwrap());
        let kept = without_hop_headers(headers);
        assert!(kept.contains_key("etag") && !kept.contains_key("connection") && !kept.contains_key("content-length"));
    }
}
