use futures::TryFutureExt as _;
use http_body_util::BodyExt as _;
use crate::internal::http::dial_dnscache::dial_context_with_lookup_host;
use crate::internal::http::dial_linux::DialContext;
use crate::internal::http::tlsconf::new_client_config;
use s3lite_tlskit::config::TlsConfig;
use anyhow::anyhow;
use bytes::Bytes;
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use async_trait::async_trait;
use s3lite_kernel::domain::kernel::roundtrip::{
    HttpResponse, ReqBody, RoundTripper,
};
use crate::internal::http::transports::user_host::{is_loopback_host, transport_error};
use crate::internal::http::transports::pool_inner::PoolInner;
use crate::internal::http::transports::transport_pool::TransportPool;
use crate::internal::http::transports::sent_signal::SentSignal;
use crate::internal::http::transports::transport_conn_settings::TransportConnSettings;
use crate::internal::http::transports::TransportConnector;

// http.Transport (only the fields used here)
#[derive(Default)]
pub struct Transport {
    pub proxy_from_environment: bool, // Proxy: http.ProxyFromEnvironment
    pub dial_context: Option<DialContext>,
    pub max_idle_conns_per_host: i32,
    pub write_buffer_size: usize,
    pub read_buffer_size: usize,
    pub idle_conn_timeout: Duration,
    pub response_header_timeout: Duration,
    pub tls_handshake_timeout: Duration,
    pub tls_client_config: Option<Box<TlsConfig>>,
    pub force_attempt_http2: bool,
    pub disable_compression: bool,
    // Rust-only: the connection pool (hyper client), built from the fields above on the first RoundTrip.
    pub(super) pool: TransportPool,
}

// A copy of a Transport is configured independently (the reference copies the struct before `tr.Field = ..`
// tweaks), so it starts with its own, empty connection pool.
impl Clone for Transport {
    fn clone(&self) -> Self {
        Transport {
            proxy_from_environment: self.proxy_from_environment,
            dial_context: self.dial_context.clone(),
            max_idle_conns_per_host: self.max_idle_conns_per_host,
            write_buffer_size: self.write_buffer_size,
            read_buffer_size: self.read_buffer_size,
            idle_conn_timeout: self.idle_conn_timeout,
            response_header_timeout: self.response_header_timeout,
            tls_handshake_timeout: self.tls_handshake_timeout,
            tls_client_config: self.tls_client_config.clone(),
            force_attempt_http2: self.force_attempt_http2,
            disable_compression: self.disable_compression,
            pool: TransportPool::default(),
        }
    }
}

#[async_trait]
impl RoundTripper for Transport {
    // The streaming exchange: the request body is streamed from the caller, the response body to the caller (no
    // gzip decoding, the caller sees the bytes the peer sent).
    async fn round_trip_streaming(&self, req: http::Request<ReqBody>) -> Result<http::Response<ReqBody>> {
        let (parts, body) = req.into_parts();
        let (sent_tx, sent_rx) = tokio::sync::oneshot::channel::<()>();
        let body: ReqBody = SentSignal::new(body, sent_tx).boxed_unsync();
        let resp = self.send(hyper::Request::from_parts(parts, body), Some(sent_rx)).await?;
        Ok(resp.map(|body| body.map_err(std::io::Error::other).boxed_unsync()))
    }

    // The buffered exchange: the response body is read to the end here and a gzip body decoded.
    async fn round_trip_stream(&self, req: http::Request<ReqBody>) -> Result<HttpResponse> {
        use http_body_util::BodyExt;
        let (mut parts, body) = req.into_parts();
        // Transport.DisableCompression == false: ask for gzip and transparently decode it (the reference does the
        // same unless the caller set Accept-Encoding or Range itself).
        let mut gunzip = false;
        if !self.disable_compression
            && parts.method != http::Method::HEAD
            && !parts.headers.contains_key(http::header::ACCEPT_ENCODING)
            && !parts.headers.contains_key(http::header::RANGE)
        {
            parts.headers.insert(http::header::ACCEPT_ENCODING, http::HeaderValue::from_static("gzip"));
            gunzip = true;
        }
        let (sent_tx, sent_rx) = tokio::sync::oneshot::channel::<()>();
        let body: ReqBody = SentSignal::new(body, sent_tx).boxed_unsync();
        let hreq = hyper::Request::from_parts(parts, body);
        let resp = self.send(hreq, Some(sent_rx)).await?;
        let (mut parts, body) = resp.into_parts();
        let mut data = body.collect().await.map_err(|error| anyhow::Error::new(error).context("net/http: read response body"))?.to_bytes();
        if gunzip && parts.headers.get(http::header::CONTENT_ENCODING).map(|header_value| header_value.as_bytes().eq_ignore_ascii_case(b"gzip")).unwrap_or(false) {
            use std::io::Read;
            let mut out = Vec::new();
            flate2::read::MultiGzDecoder::new(&data[..]).read_to_end(&mut out)?;
            data = Bytes::from(out);
            parts.headers.remove(http::header::CONTENT_ENCODING);
            parts.headers.remove(http::header::CONTENT_LENGTH);
        }
        Ok(http::Response::from_parts(parts, data))
    }
}

impl Transport {
fn pool(&self) -> Result<Arc<PoolInner>> {
        let mut guard = self.pool.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(pool) = &*guard {
            return Ok(pool.clone());
        }
        let tls_cfg = self.tls_client_config.as_deref().cloned().unwrap_or_default();
        new_client_config(&tls_cfg, self.force_attempt_http2).map(|tls| {
            let pool = Arc::new(self.new_pool(tls));
            *guard = Some(pool.clone());
            pool
        })
    }

    // The connection pool of this transport's settings, with the client config of its TLS settings.
    fn new_pool(&self, tls: rustls::ClientConfig) -> PoolInner {
        let proxy = if self.proxy_from_environment { Some(Arc::new(hyper_util::client::proxy::matcher::Matcher::from_env())) } else { None };
        let connector = TransportConnector(Arc::new(TransportConnSettings {
            // http.DefaultTransport dials with a 30s net.Dialer; a configured DialContext replaces it.
            dial: self.dial_context.clone().unwrap_or_else(|| dial_context_with_lookup_host(None, None)),
            tls: Arc::new(tls),
            tls_handshake_timeout: self.tls_handshake_timeout,
            proxy: proxy.clone(),
        }));
        let mut builder = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new());
        builder.timer(hyper_util::rt::TokioTimer::new()).pool_timer(hyper_util::rt::TokioTimer::new());
        builder.pool_max_idle_per_host(if self.max_idle_conns_per_host > 0 { self.max_idle_conns_per_host as usize } else { 2 });
        builder.pool_idle_timeout(if self.idle_conn_timeout.is_zero() { None } else { Some(self.idle_conn_timeout) });
        if self.read_buffer_size >= 8192 {
            builder.http1_read_buf_exact_size(self.read_buffer_size);
        }
        PoolInner { client: builder.build(connector), proxy }
    }

// send - RoundTrip on the pool. `sent` fires when the request body has been written; ResponseHeaderTimeout
    // counts from there (immediately when there is no signal).
    pub(super) async fn send(&self, req: hyper::Request<ReqBody>, sent: Option<tokio::sync::oneshot::Receiver<()>>) -> Result<hyper::Response<hyper::body::Incoming>> {
        futures::future::ready(self.pool()).and_then(|pool| self.send_on(pool, req, sent)).await
    }

    async fn send_on(&self, pool: Arc<PoolInner>, mut req: hyper::Request<ReqBody>, sent: Option<tokio::sync::oneshot::Receiver<()>>) -> Result<hyper::Response<hyper::body::Incoming>> {
        // forward proxy for plain http: credentials travel in a header of the request itself
        if let Some(proxy_matcher) = &pool.proxy
            && req.uri().scheme_str() == Some("http") && !req.uri().host().map(is_loopback_host).unwrap_or(false)
                && let Some(authorization) = proxy_matcher.intercept(req.uri()).and_then(|i| i.basic_auth().cloned()) {
                    req.headers_mut().insert(http::header::PROXY_AUTHORIZATION, authorization);
                }
        let (method, uri) = (req.method().clone(), req.uri().to_string());
        let fut = pool.client.request(req);
        let rht = self.response_header_timeout;
        if rht.is_zero() {
            return fut.await.map_err(|error| transport_error(error, &method, &uri));
        }
        tokio::pin!(fut);
        let timeout = async move {
            if let Some(receiver) = sent {
                let _ = receiver.await;
            }
            tokio::time::sleep(rht).await
        };
        tokio::select! {
            result = &mut fut => result.map_err(|error| transport_error(error, &method, &uri)),
            _ = timeout => Err(anyhow!("net/http: timeout awaiting response headers")),
        }
    }
}

#[cfg(test)]
mod tests;
