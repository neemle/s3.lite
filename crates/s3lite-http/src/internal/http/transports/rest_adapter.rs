use http_body_util::BodyExt as _;
use crate::internal::http::dial_dnscache::{Conn, LookupHost, dial_context_with_lookup_host, net_join_host_port};
use crate::internal::http::dial_linux::{DialContext, new_internode_dial_context};
use crate::internal::http::listener::TCPOptions;
use crate::internal::http::tlsconf::new_client_config;
use crate::internal::http::tlsverify::{go_dial_error, go_tls_connect_error};
use s3lite_tlskit::config::TlsConfig;
use anyhow::{anyhow, bail};
use bytes::Bytes;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use async_trait::async_trait;
use tokio_util::sync::CancellationToken;
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;
use futures::FutureExt;
use s3lite_kernel::domain::kernel::roundtrip::{
    DEFAULT_TRANSPORT, HttpRequest, HttpResponse, ReqBody, RoundTripper, async_reader_body,
    body_reader, collect_response, empty_body, full_body, round_trip_ctx,
};
use hyper_util::client::legacy::connect::{Connected, Connection};
use crate::internal::http::transports::user_host::reader_body;

// ---- adapter between the RoundTripper traits (internal::http, rest::client) ----

// restAdapter lets an internal::http RoundTripper (globalInternodeTransport) be used by rest::NewClient.
pub struct RestAdapter(pub Arc<dyn RoundTripper>);

#[async_trait]
impl crate::internal::rest::RoundTripper for RestAdapter {
    async fn round_trip(&self, mut req: crate::internal::rest::HttpRequest) -> Result<crate::internal::rest::HttpResponse> {
        use std::io::Read;
        let mut builder = http::Request::builder().method(req.method.as_str()).uri(req.url.to_string());
        if let Some(headers) = builder.headers_mut() {
            *headers = req.header.clone();
        }
        // A reader of unknown length (no GetBody, no ContentLength: the netperf reader) is streamed.
        let streamed = req.body.is_some() && req.get_body.is_none() && req.content_length <= 0;
        let response = if streamed {
            self.0.round_trip_stream(builder.body(reader_body(req.body.take().unwrap()))?).await?
        } else {
            let mut data = Vec::new();
            if let Some(mut body) = req.body.take() {
                body.read_to_end(&mut data)?;
            }
            self.0.round_trip(builder.body(Bytes::from(data))?).await?
        };
        let (parts, data) = response.into_parts();
        Ok(crate::internal::rest::HttpResponse {
            status: parts.status.to_string(),
            status_code: parts.status.as_u16(),
            header: parts.headers,
            body: Box::new(crate::internal::rest::NopCloser(std::io::Cursor::new(data))),
        })
    }
}
