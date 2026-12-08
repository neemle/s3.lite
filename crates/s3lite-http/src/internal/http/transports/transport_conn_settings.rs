use crate::internal::http::dial_dnscache::{Conn, net_join_host_port};
use crate::internal::http::dial_linux::DialContext;
use crate::internal::http::tlsverify::{wire_dial_error, wire_tls_connect_error};
use anyhow::{anyhow, bail};
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use crate::internal::http::transports::user_host::{bare_host, is_loopback_host, proxy_tunnel};
use crate::internal::http::transports::TransportConn;

pub(super) struct TransportConnSettings {
    pub(super) dial: DialContext,
    pub(super) tls: Arc<rustls::ClientConfig>,
    pub(super) tls_handshake_timeout: Duration,
    pub(super) proxy: Option<Arc<hyper_util::client::proxy::matcher::Matcher>>,
}

impl TransportConnSettings {
pub(super) async fn connect(&self, uri: http::Uri) -> Result<TransportConn> {
        let https = match uri.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            other => bail!("net/http: unsupported protocol scheme {:?}", other.unwrap_or("")),
        };
        // a URI with a scheme has an authority and so a host
        let host = bare_host(uri.host().unwrap_or_default());
        let port = uri.port_u16().unwrap_or(if https { 443 } else { 80 });
        let target = net_join_host_port(&host, &port.to_string());
        let proxy = if is_loopback_host(&host) { None } else { self.proxy.as_ref().and_then(|proxy_matcher| proxy_matcher.intercept(&uri)) };
        let (connection, via_proxy) = self.dial_target(&target, https, proxy.as_ref()).await?;

        if !https {
            return Ok(TransportConn { io: hyper_util::rt::TokioIo::new(connection), via_proxy, negotiated_h2: false });
        }
        let stream = self.handshake(&host, connection).await?;
        let negotiated_h2 = stream.get_ref().1.alpn_protocol() == Some(b"h2".as_slice());
        Ok(TransportConn { io: hyper_util::rt::TokioIo::new(Box::new(stream) as Conn), via_proxy, negotiated_h2 })
    }

// Dials the target, directly or through the forward proxy (a CONNECT tunnel for https); `true` when a plain http
    // request goes through the proxy (absolute-form request line).
    async fn dial_target(&self, target: &str, https: bool, proxy: Option<&hyper_util::client::proxy::matcher::Intercept>) -> Result<(Conn, bool)> {
        let ctx = CancellationToken::new();
        let Some(proxy) = proxy else {
            let connection = (self.dial)(ctx, "tcp".to_string(), target.to_string()).await.map_err(|error| wire_dial_error(target, error))?;
            return Ok((connection, false));
        };
        let proxy_uri = proxy.uri();
        if proxy_uri.scheme_str().is_some_and(|scheme| scheme != "http") {
            bail!("net/http: proxy scheme {:?} is not supported", proxy_uri.scheme_str().unwrap_or(""));
        }
        let proxy_host = bare_host(proxy_uri.host().unwrap_or_default());
        let proxy_port = proxy_uri.port_u16().unwrap_or(80);
        let mut connection = (self.dial)(ctx, "tcp".to_string(), net_join_host_port(&proxy_host, &proxy_port.to_string())).await?;
        if https {
            proxy_tunnel(&mut connection, target, proxy.basic_auth()).await?;
        }
        Ok((connection, !https))
    }

// The TLS handshake with the host name, bounded by the handshake timeout.
    async fn handshake(&self, host: &str, connection: Conn) -> Result<tokio_rustls::client::TlsStream<Conn>> {
        let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|error| anyhow!("tls: invalid server name {:?}: {}", host, error))?;
        let handshake = tokio_rustls::TlsConnector::from(self.tls.clone()).connect(name, connection);
        if self.tls_handshake_timeout.is_zero() {
            return handshake.await.map_err(wire_tls_connect_error);
        }
        tokio::time::timeout(self.tls_handshake_timeout, handshake).await.map_err(|_| anyhow!("net/http: TLS handshake timeout"))?.map_err(wire_tls_connect_error)
    }
}

#[cfg(test)]
mod tests;
