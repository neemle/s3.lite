//! Proxying of a call to the node that owns a token (heal sequences, batch jobs): the reply of that node is the reply of
//! this call.
use super::admin::AdminCall;
use crate::cmd::node;
use crate::cmd::peer_rest_server::reply;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_services::cmd::{
    PoolDecommissionControl, ProxiedReply, ProxyCtx, host, proxy_head_by_node_index,
    proxy_head_by_token,
};
use s3lite_types::cmd::endpoint;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use axum::body::Body;
use axum::response::Response;
use bytes::Bytes;
use http::StatusCode;

impl AdminCall {
    /// Sends the request to the node a token points to (`token` carries the index of the node after the key separator).
    /// Returns the token without the node index, and the reply of the other node when one was produced: its answer, or with
    /// `return_err` the error of the failed proxying. `None` when the token points to this node (or to none).
    pub(crate) async fn proxy_by_token(&self, token: &str, body: Bytes, return_err: bool) -> (String, Option<Response>) {
        let pc = ProxyCtx { rt: self.app.host_ports(), ctx: &self.ctx };
        let (sub_token, reply) = proxy_head_by_token(&pc, &self.head, &body, token, return_err).await;
        (sub_token, reply.map(buffered_reply))
    }

    /// Sends the request to the node with the index in the proxy endpoints (another node only). The reply of that node
    /// when the proxying worked.
    pub(crate) async fn proxy_by_node(&self, node: i32, return_err: bool) -> Option<Response> {
        let pc = ProxyCtx { rt: self.app.host_ports(), ctx: &self.ctx };
        proxy_head_by_node_index(&pc, &self.head, node, return_err).await.map(buffered_reply)
    }

    /// Sends the request to another node with the host name. The reply of that node when the proxying worked.
    pub(crate) async fn proxy_to_host(&self, host: &str) -> Option<Response> {
        let endpoints = self.host.node.proxy_endpoints();
        for (node, endpoint) in endpoints.iter().enumerate() {
            if endpoint.host == host && !endpoint.is_local && let Some(reply) = self.proxy_by_node(i32::try_from(node).ok()?, false).await {
                return Some(reply);
            }
        }
        None
    }
}

/// The reply of another node as a response.
fn buffered_reply(reply: ProxiedReply) -> Response {
    let mut resp = Response::new(Body::from(reply.body));
    *resp.status_mut() = u16::try_from(reply.status).ok().and_then(|status| StatusCode::from_u16(status).ok()).unwrap_or(StatusCode::BAD_GATEWAY);
    resp.headers_mut().extend(reply.headers);
    resp
}
