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
use crate::internal::http::transports::ua_transport::UaTransport;

// WithUserAgent wraps an existing transport with custom User-Agent
pub fn with_user_agent(runtime: Arc<dyn RoundTripper>, get_ua: impl Fn() -> String) -> Arc<dyn RoundTripper> {
    Arc::new(UaTransport {
        ua: get_ua(),
        rt: runtime,
    })
}

pub(super) fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.trim_start_matches('[').trim_end_matches(']').parse::<std::net::IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false)
}

// proxyTunnel - HTTP CONNECT through a forward proxy (`c` is the connection to the proxy).
pub(super) async fn proxy_tunnel(connection: &mut Conn, target: &str, auth: Option<&http::HeaderValue>) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut request = format!("CONNECT {t} HTTP/1.1\r\nHost: {t}\r\n", t = target);
    if let Some(authorization) = auth {
        request.push_str(&format!("Proxy-Authorization: {}\r\n", authorization.to_str()?));
    }
    request.push_str("\r\n");
    connection.write_all(request.as_bytes()).await?;
    connection.flush().await?;
    let mut head: Vec<u8> = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 16 << 10 {
            bail!("net/http: proxy CONNECT response too large");
        }
        if connection.read(&mut byte).await? == 0 {
            bail!("net/http: unexpected EOF reading proxy CONNECT response");
        }
        head.push(byte[0]);
    }
    let line = String::from_utf8_lossy(head.split(|&x| x == b'\n').next().unwrap_or_default()).trim().to_string();
    if line.split_whitespace().nth(1) != Some("200") {
        bail!("net/http: proxy CONNECT to {} failed: {}", target, line);
    }
    Ok(())
}

// The host of a URL without the brackets of an IPv6 literal.
pub(super) fn bare_host(host: &str) -> String {
    host.trim_start_matches('[').trim_end_matches(']').to_string()
}

// transportError - a failed round trip with the whole cause chain in its message (like Go's
// `Get "http://x": dial tcp 1.2.3.4:80: connect: connection refused`); an io::Error in the chain keeps its kind.
pub(super) fn transport_error(error: hyper_util::client::legacy::Error, method: &http::Method, uri: &str) -> Error {
    // net/http: *url.Error{Op: "Get", URL: ..., Err: ...} reads `Get "https://host/path?query": cause`; a connect error
    // has no text of its own (the dial or TLS error is the cause).
    let own_text = if error.is_connect() { String::new() } else { error.to_string() };
    let causes: Vec<&(dyn std::error::Error + 'static)> = std::iter::successors(std::error::Error::source(&error), |cause| cause.source()).collect();
    let message = causes.iter().fold(own_text, |mut message, cause| {
        if !message.is_empty() {
            message.push_str(": ");
        }
        message.push_str(&cause.to_string());
        message
    });
    let kind = causes.iter().find_map(|cause| cause.downcast_ref::<std::io::Error>()).map(std::io::Error::kind);
    let method_name = method.as_str();
    let op = format!("{}{}", &method_name[..1], method_name[1..].to_ascii_lowercase());
    let message = format!("{} {:?}: {}", op, uri, message);
    match kind {
        Some(kind) => Error::new(std::io::Error::new(kind, message)),
        None => anyhow!(message),
    }
}

// readerBody streams a blocking reader as a request body, 128 KiB per frame, until it returns EOF.
pub(super) fn reader_body(reader: Box<dyn crate::internal::ioutil::IoReadCloser + Send>) -> ReqBody {
    let frames = futures::stream::unfold(reader, |mut reader| async move {
        use std::io::Read;
        let mut buffer = vec![0u8; 128 * 1024];
        match reader.read(&mut buffer) {
            Ok(0) => None,
            Ok(n) => {
                buffer.truncate(n);
                Some((Ok(hyper::body::Frame::data(Bytes::from(buffer))), reader))
            }
            Err(error) => Some((Err(error), reader)),
        }
    });
    http_body_util::StreamBody::new(frames).boxed_unsync()
}
