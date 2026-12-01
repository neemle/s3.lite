//! PORT OF go-src/internal/http/dial_dnscache.go (80 lines)
#![warn(unused_must_use)]
use crate::internal::http::dial_linux::DialContext;
use crate::internal::http::listener::{ControlFn, new_socket, raw_conn_of};
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use futures::future::BoxFuture;
use futures::FutureExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::CancellationToken;

// ---- stand-ins for Go's net package (net.Conn, net.Dialer, helpers) ----

// NetConn - stand-in for Go's net.Conn.
pub trait NetConn: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> NetConn for T {}

// Conn - boxed net.Conn.
pub type Conn = Box<dyn NetConn>;

// net_SplitHostPort - stand-in for net.SplitHostPort.
pub fn net_split_host_port(hostport: &str) -> Result<(String, String)> {
    if let Some(rest) = hostport.strip_prefix('[') {
        let end = rest.find(']').ok_or_else(|| anyhow!("address {}: missing ']' in address", hostport))?;
        let host = &rest[..end];
        let after = &rest[end + 1..];
        let port = after.strip_prefix(':').ok_or_else(|| anyhow!("address {}: missing port in address", hostport))?;
        return Ok((host.to_string(), port.to_string()));
    }
    let i = hostport.rfind(':').ok_or_else(|| anyhow!("address {}: missing port in address", hostport))?;
    let host = &hostport[..i];
    if host.contains(':') {
        bail!("address {}: too many colons in address", hostport);
    }
    Ok((host.to_string(), hostport[i + 1..].to_string()))
}

// net_JoinHostPort - stand-in for net.JoinHostPort.
pub fn net_join_host_port(host: &str, port: &str) -> String {
    if host.contains(':') {
        return format!("[{}]:{}", host, port);
    }
    format!("{}:{}", host, port)
}

// net_Dialer - stand-in for net.Dialer.
#[derive(Clone, Default)]
pub struct NetDialer {
    pub timeout: Duration,
    pub keep_alive: Duration,
    pub control: Option<ControlFn>,
}

impl NetDialer {
    pub async fn dial_context(&self, ctx: CancellationToken, network: &str, address: &str) -> Result<Conn> {
        let mut dial = std::pin::pin!(self.dial_addresses(network, address));
        self.wait_for_dial(ctx, address, dial.as_mut()).await
    }

    async fn wait_for_dial(
        &self,
        ctx: CancellationToken,
        address: &str,
        dial: Pin<&mut (dyn Future<Output = Result<Conn>> + Send)>,
    ) -> Result<Conn> {
        let connect = async {
            if self.timeout.is_zero() {
                return dial.await;
            }
            match tokio::time::timeout(self.timeout, dial).await {
                Ok(result) => result,
                Err(_) => Err(anyhow!("dial tcp {}: i/o timeout", address)),
            }
        };
        tokio::select! {
            result = connect => result,
            _ = ctx.cancelled() => Err(anyhow!("operation was canceled")),
        }
    }

    /// Resolves `address` and connects to the first of its addresses that answers.
    async fn dial_addresses(&self, network: &str, address: &str) -> Result<Conn> {
        let socket_addresses: Vec<SocketAddr> = tokio::net::lookup_host(address.to_string()).await?.collect();
        let mut last: Error = anyhow!("dial {}: no suitable address found", address);
        for socket_address in socket_addresses {
            let connected = self.dial_socket(new_socket(socket_address), socket_address, network, address).await;
            match connected {
                Ok(stream) => return Ok(self.keep_alive(stream)),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    async fn dial_socket(
        &self,
        socket: std::io::Result<tokio::net::TcpSocket>,
        socket_address: SocketAddr,
        network: &str,
        address: &str,
    ) -> Result<tokio::net::TcpStream> {
        let socket = socket?;
        if let Some(control) = &self.control {
            control(network, address, raw_conn_of(&socket))?;
        }
        socket.connect(socket_address).await.map_err(Error::from)
    }

    /// Go dials with TCP_NODELAY on, and net.Dialer.KeepAlive > 0 selects the keep-alive period
    /// (idle time and probe interval); zero means the default (15s).
    fn keep_alive(&self, stream: tokio::net::TcpStream) -> Conn {
        let _ = stream.set_nodelay(true);
        let period = if self.keep_alive.is_zero() { Duration::from_secs(15) } else { self.keep_alive };
        let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(period).with_interval(period));
        Box::new(stream)
    }
}

// LookupHost is a function to make custom lookupHost for optional cached DNS requests
pub type LookupHost = Arc<dyn Fn(CancellationToken, String) -> BoxFuture<'static, Result<Vec<String>>> + Send + Sync>;

// net.DefaultResolver.LookupHost
pub(crate) fn net_default_resolver_lookup_host(_ctx: CancellationToken, host: String) -> BoxFuture<'static, Result<Vec<String>>> {
    async move {
        let addrs = tokio::net::lookup_host((host.as_str(), 0)).await?;
        Ok(addrs.map(|address| address.ip().to_string()).collect())
    }
    .boxed()
}

// DialContextWithLookupHost is a helper function which returns `net.DialContext` function.
// It randomly fetches an IP via custom LookupHost function and dials it by the given dial
// function. LookupHost may implement an internal DNS caching implementation, lookupHost
// input if nil then net.DefaultResolver.LookupHost is used.
//
// It dials one by one and returns first connected `net.Conn`.
// If it fails to dial all IPs from cache it returns first error. If no baseDialFunc
// is given, it sets default dial function.
//
// You can use returned dial function for `http.Transport.DialContext`.
//
// In this function, it uses functions from `rand` package. To make it really random,
// you MUST call `rand.Seed` and change the value from the default in your application
pub fn dial_context_with_lookup_host(lookup_host: Option<LookupHost>, base_dial_ctx: Option<DialContext>) -> DialContext {
    let dialer = Arc::new(LookupDialer {
        lookup_host: lookup_host.unwrap_or_else(|| Arc::new(net_default_resolver_lookup_host)),
        base_dial: base_dial_ctx.unwrap_or_else(default_dial_context),
    });
    Arc::new(move |ctx: CancellationToken, _network: String, address: String| {
        let dialer = dialer.clone();
        async move { dialer.dial(ctx, address).await }.boxed()
    })
}

/// The dial function of `http.DefaultTransport`.
fn default_dial_context() -> DialContext {
    let dialer = NetDialer { timeout: Duration::from_secs(30), keep_alive: Duration::from_secs(30), control: None };
    Arc::new(move |ctx: CancellationToken, network: String, address: String| {
        let dialer = dialer.clone();
        async move { dialer.dial_context(ctx, &network, &address).await }.boxed()
    })
}

/// Dials the addresses a host name resolves to, one by one, through the base dial function.
struct LookupDialer {
    lookup_host: LookupHost,
    base_dial: DialContext,
}

impl LookupDialer {
    async fn dial(&self, ctx: CancellationToken, address: String) -> Result<Conn> {
        let (host, port) = net_split_host_port(&address)?;

        if host.parse::<std::net::IpAddr>().is_ok() {
            // For IP only setups there is no need for DNS lookups.
            return (self.base_dial)(ctx, "tcp".to_string(), address).await;
        }

        let ips = (self.lookup_host)(ctx.clone(), host).await?;
        let mut last_error: Option<Error> = None;
        for ip in ips {
            match (self.base_dial)(ctx.clone(), "tcp".to_string(), net_join_host_port(&ip, &port)).await {
                Ok(connection) => return Ok(connection),
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("no addresses to dial")))
    }
}

#[cfg(test)]
mod control_tests;
