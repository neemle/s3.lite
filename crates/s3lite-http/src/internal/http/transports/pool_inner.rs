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
use crate::internal::http::transports::hyper_client::HyperClient;

pub(super) struct PoolInner {
    pub(super) client: HyperClient,
    pub(super) proxy: Option<Arc<hyper_util::client::proxy::matcher::Matcher>>,
}
