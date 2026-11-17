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
