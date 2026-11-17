//! Proxying of a call to the node that owns a token (heal sequences, batch jobs): the reply of that node is the reply of
//! this call.
use super::admin::AdminCall;
use super::super::*;
use axum::body::Body;
use axum::response::Response;
use bytes::Bytes;
use http::{HeaderName, HeaderValue, StatusCode};

impl AdminCall {
    /// Sends the request to the node a token points to (`token` carries the index of the node after the key separator).
    /// Returns the token without the node index, and the reply of the other node when one was produced: its answer, or with
    /// `return_err` the error of the failed proxying. `None` when the token points to this node (or to none).
    pub async fn proxy_by_token(&self, token: &str, body: Bytes, return_err: bool) -> (String, Option<Response>) {
        let mut shim = self.shim();
        shim.ContentLength = i64::try_from(body.len()).unwrap_or(-1);
        shim.Body = crate::vendor::net_http::Body::from_bytes(body.to_vec());
        let mut w = crate::vendor::net_http::BufferedResponseWriter::default();
        let pc = ProxyCtx { rt: &self.app.rt, ctx: &self.ctx };
        let (subToken, _, _) = proxyRequestByToken(&pc, &mut w, &mut shim, token, return_err).await;
        (subToken, w.wroteHeader.then(|| buffered_reply(w)))
    }

    /// Sends the request to the node with the index in the proxy endpoints (another node only). The reply of that node
    /// when the proxying worked.
    pub async fn proxy_by_node(&self, node: i32, return_err: bool) -> Option<Response> {
        let mut shim = self.shim();
        let mut w = crate::vendor::net_http::BufferedResponseWriter::default();
        let pc = ProxyCtx { rt: &self.app.rt, ctx: &self.ctx };
        let (proxied, success) = proxyRequestByNodeIndex(&pc, &mut w, &mut shim, node, return_err).await;
        (proxied && success).then(|| buffered_reply(w))
    }

    /// Sends the request to another node with the host name. The reply of that node when the proxying worked.
    pub async fn proxy_to_host(&self, host: &str) -> Option<Response> {
        let endpoints = self.app.rt.proxy_endpoints.read().clone();
        for (node, ep) in endpoints.iter().enumerate() {
            if ep.Host == host && !ep.IsLocal && let Some(reply) = self.proxy_by_node(i32::try_from(node).ok()?, false).await {
                return Some(reply);
            }
        }
        None
    }
}

/// The reply a shim writer collected.
fn buffered_reply(w: crate::vendor::net_http::BufferedResponseWriter) -> Response {
    let mut resp = Response::new(Body::from(w.Body));
    *resp.status_mut() = u16::try_from(w.Code).ok().and_then(|c| StatusCode::from_u16(c).ok()).unwrap_or(StatusCode::BAD_GATEWAY);
    for (k, vs) in w.HeaderMap.iter() {
        for v in vs {
            if let (Ok(n), Ok(v)) = (HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(v)) {
                resp.headers_mut().append(n, v);
            }
        }
    }
    resp
}
