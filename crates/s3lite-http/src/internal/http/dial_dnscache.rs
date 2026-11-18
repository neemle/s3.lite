//! PORT OF go-src/internal/http/dial_dnscache.go (80 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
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
        let fut = async {
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host(address.to_string()).await?.collect();
            let mut last: Option<Error> = None;
            for socket_address in addrs {
                let sock = if socket_address.is_ipv4() { tokio::net::TcpSocket::new_v4()? } else { tokio::net::TcpSocket::new_v6()? };
                if let Some(control) = &self.control {
                    let _ = control(network, address, raw_conn_of(&sock));
                }
                match sock.connect(socket_address).await {
                    Ok(stream) => {
                        // Go dials with TCP_NODELAY on, and net.Dialer.KeepAlive > 0 selects the keep-alive period
                        // (idle time and probe interval); zero means the default (15s).
                        let _ = stream.set_nodelay(true);
                        let ka = if self.keep_alive.is_zero() { Duration::from_secs(15) } else { self.keep_alive };
                        let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(ka).with_interval(ka));
                        return Ok(Box::new(stream) as Conn);
                    }
                    Err(error) => last = Some(error.into()),
                }
            }
            Err(last.unwrap_or_else(|| anyhow!("dial {}: no suitable address found", address)))
        };
        let fut = async {
            if self.timeout > Duration::ZERO {
                match tokio::time::timeout(self.timeout, fut).await {
                    Ok(result) => result,
                    Err(_) => Err(anyhow!("dial tcp {}: i/o timeout", address)),
                }
            } else {
                fut.await
            }
        };
        tokio::select! {
            result = fut => result,
            _ = ctx.cancelled() => Err(anyhow!("operation was canceled")),
        }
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
    let lookup_host: LookupHost = match lookup_host {
        Some(lookup) => lookup,
        None => Arc::new(net_default_resolver_lookup_host),
    };

    let base_dial_ctx: DialContext = match base_dial_ctx {
        Some(dial) => dial,
        None => {
            // This is same as which `http.DefaultTransport` uses.
            let dialer = NetDialer {
                timeout: Duration::from_secs(30),
                keep_alive: Duration::from_secs(30),
                control: None,
            };
            Arc::new(move |ctx: CancellationToken, network: String, address: String| {
                let dialer = dialer.clone();
                async move { dialer.dial_context(ctx, &network, &address).await }.boxed()
            })
        }
    };

    Arc::new(move |ctx: CancellationToken, _network: String, address: String| {
        let lookup_host = lookup_host.clone();
        let base_dial_ctx = base_dial_ctx.clone();
        async move {
            let (host, port) = net_split_host_port(&address)?;

            if host.parse::<std::net::IpAddr>().is_ok() {
                // For IP only setups there is no need for DNS lookups.
                return base_dial_ctx(ctx, "tcp".to_string(), address).await;
            }

            let ips = lookup_host(ctx.clone(), host).await?;

            let mut connection: Option<Conn> = None;
            let mut err: Option<Error> = None;
            for ip in ips {
                match base_dial_ctx(ctx.clone(), "tcp".to_string(), net_join_host_port(&ip, &port)).await {
                    Ok(dialed) => {
                        connection = Some(dialed);
                        err = None;
                        break;
                    }
                    Err(error) => err = Some(error),
                }
            }

            match (connection, err) {
                (Some(connection), _) => Ok(connection),
                (None, Some(error)) => Err(error),
                (None, None) => Err(anyhow!("no addresses to dial")),
            }
        }
        .boxed()
    })
}
