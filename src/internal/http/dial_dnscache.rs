//! PORT OF go-src/internal/http/dial_dnscache.go (80 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
pub fn net_SplitHostPort(hostport: &str) -> Result<(String, String)> {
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
pub fn net_JoinHostPort(host: &str, port: &str) -> String {
    if host.contains(':') {
        return format!("[{}]:{}", host, port);
    }
    format!("{}:{}", host, port)
}

// net_Dialer - stand-in for net.Dialer.
#[derive(Clone, Default)]
pub struct net_Dialer {
    pub Timeout: Duration,
    pub KeepAlive: Duration,
    pub Control: Option<ControlFn>,
}

impl net_Dialer {
    pub async fn DialContext(&self, ctx: CancellationToken, network: &str, address: &str) -> Result<Conn> {
        let fut = async {
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host(address.to_string()).await?.collect();
            let mut last: Option<Error> = None;
            for a in addrs {
                let sock = if a.is_ipv4() { tokio::net::TcpSocket::new_v4()? } else { tokio::net::TcpSocket::new_v6()? };
                if let Some(c) = &self.Control {
                    let _ = c(network, address, raw_conn_of(&sock));
                }
                match sock.connect(a).await {
                    Ok(s) => {
                        // Go dials with TCP_NODELAY on, and net.Dialer.KeepAlive > 0 selects the keep-alive period
                        // (idle time and probe interval); zero means the default (15s).
                        let _ = s.set_nodelay(true);
                        let ka = if self.KeepAlive.is_zero() { Duration::from_secs(15) } else { self.KeepAlive };
                        let _ = socket2::SockRef::from(&s).set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(ka).with_interval(ka));
                        return Ok(Box::new(s) as Conn);
                    }
                    Err(e) => last = Some(e.into()),
                }
            }
            Err(last.unwrap_or_else(|| anyhow!("dial {}: no suitable address found", address)))
        };
        let fut = async {
            if self.Timeout > Duration::ZERO {
                match tokio::time::timeout(self.Timeout, fut).await {
                    Ok(r) => r,
                    Err(_) => Err(anyhow!("dial tcp {}: i/o timeout", address)),
                }
            } else {
                fut.await
            }
        };
        tokio::select! {
            r = fut => r,
            _ = ctx.cancelled() => Err(anyhow!("operation was canceled")),
        }
    }
}

// LookupHost is a function to make custom lookupHost for optional cached DNS requests
pub type LookupHost = Arc<dyn Fn(CancellationToken, String) -> BoxFuture<'static, Result<Vec<String>>> + Send + Sync>;

// net.DefaultResolver.LookupHost
pub fn net_DefaultResolver_LookupHost(ctx: CancellationToken, host: String) -> BoxFuture<'static, Result<Vec<String>>> {
    async move {
        let addrs = tokio::net::lookup_host((host.as_str(), 0)).await?;
        Ok(addrs.map(|a| a.ip().to_string()).collect())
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
pub fn DialContextWithLookupHost(lookupHost: Option<LookupHost>, baseDialCtx: Option<DialContext>) -> DialContext {
    let lookupHost: LookupHost = match lookupHost {
        Some(l) => l,
        None => Arc::new(net_DefaultResolver_LookupHost),
    };

    let baseDialCtx: DialContext = match baseDialCtx {
        Some(b) => b,
        None => {
            // This is same as which `http.DefaultTransport` uses.
            let d = net_Dialer {
                Timeout: Duration::from_secs(30),
                KeepAlive: Duration::from_secs(30),
                Control: None,
            };
            Arc::new(move |ctx: CancellationToken, network: String, addr: String| {
                let d = d.clone();
                async move { d.DialContext(ctx, &network, &addr).await }.boxed()
            })
        }
    };

    Arc::new(move |ctx: CancellationToken, network: String, addr: String| {
        let lookupHost = lookupHost.clone();
        let baseDialCtx = baseDialCtx.clone();
        async move {
            let (host, port) = net_SplitHostPort(&addr)?;

            if host.parse::<std::net::IpAddr>().is_ok() {
                // For IP only setups there is no need for DNS lookups.
                return baseDialCtx(ctx, "tcp".to_string(), addr).await;
            }

            let ips = lookupHost(ctx.clone(), host).await?;

            let mut conn: Option<Conn> = None;
            let mut err: Option<Error> = None;
            for ip in ips {
                match baseDialCtx(ctx.clone(), "tcp".to_string(), net_JoinHostPort(&ip, &port)).await {
                    Ok(c) => {
                        conn = Some(c);
                        err = None;
                        break;
                    }
                    Err(e) => err = Some(e),
                }
            }

            match (conn, err) {
                (Some(c), _) => Ok(c),
                (None, Some(e)) => Err(e),
                (None, None) => Err(anyhow!("no addresses to dial")),
            }
        }
        .boxed()
    })
}
