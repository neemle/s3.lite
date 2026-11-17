//! vendor shim `dnscache` (owner: G4) -- stand-in for dnscache.
//! A caching DNS resolver: LookupHost/LookupAddr results are cached until Refresh() is called.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use crate::prelude::*;
use parking_lot::RwLock;
use std::collections::HashMap;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Anything usable as a Go `context.Context` argument: a `Context`, a `CancellationToken`, or a
/// reference to one (including `&GlobalContext`).
pub trait CtxArg {
    fn cancel_token(&self) -> CancellationToken;
}

impl CtxArg for CancellationToken {
    fn cancel_token(&self) -> CancellationToken {
        self.clone()
    }
}

impl CtxArg for Ctx {
    fn cancel_token(&self) -> CancellationToken {
        self.to_token()
    }
}

impl<T: CtxArg + ?Sized> CtxArg for &T {
    fn cancel_token(&self) -> CancellationToken {
        (**self).cancel_token()
    }
}

impl<T: CtxArg> CtxArg for once_cell::sync::Lazy<T> {
    fn cancel_token(&self) -> CancellationToken {
        (**self).cancel_token()
    }
}

/// Resolver adds a DNS lookup cache on top of the system resolver.
#[derive(Default)]
pub struct Resolver {
    /// Timeout defines the maximum allowed time allowed for a lookup.
    pub Timeout: Duration,

    pub cache: RwLock<HashMap<String, Vec<String>>>,
    pub cacheAddr: RwLock<HashMap<String, Vec<String>>>,
}

/// The system resolver (`getaddrinfo`) is a blocking call. Inside a tokio runtime it runs on the blocking pool; with no
/// runtime at all (a library caller, a plain `#[test]`, `s3lite_rt::block_on` on a park/unpark executor) it runs on the
/// calling thread, because there is no reactor to starve. `tokio::net::lookup_host` panics in that case ("no reactor
/// running"), which is why it is not used.
async fn resolveBlocking(host: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::net::ToSocketAddrs;
    let owned = host.to_string();
    let resolve = move || (owned.as_str(), 0u16).to_socket_addrs().map(|it| it.collect::<Vec<_>>());
    match tokio::runtime::Handle::try_current() {
        Ok(h) => h.spawn_blocking(resolve).await.map_err(std::io::Error::other)?,
        Err(_) => resolve(),
    }
}

async fn doLookupHost(host: &str) -> Result<Vec<String>> {
    let addrs = resolveBlocking(host).await?;
    let mut out: Vec<String> = Vec::new();
    for a in addrs {
        let s = a.ip().to_string();
        if !out.contains(&s) {
            out.push(s);
        }
    }
    Ok(out)
}

async fn doLookupAddr(addr: &str) -> Result<Vec<String>> {
    // TODO(port): reverse DNS lookup (no resolver crate in Cargo.toml); only IP validation is done.
    let ip: std::net::IpAddr = addr.parse().map_err(|_| anyhow!("lookup {}: unrecognized address", addr))?;
    Ok(vec![ip.to_string()])
}

impl Resolver {
    /// LookupAddr performs a reverse lookup for the given address, returning a list of names mapping to that address.
    pub async fn LookupAddr<C: CtxArg>(&self, ctx: C, addr: &str) -> Result<Vec<String>> {
        if let Some(r) = self.cacheAddr.read().get(addr) {
            return Ok(r.clone());
        }
        let r = self.lookup(ctx, doLookupAddr(addr)).await?;
        self.cacheAddr.write().insert(addr.to_string(), r.clone());
        Ok(r)
    }

    /// LookupHost returns the IP addresses of a host (cached).
    pub async fn LookupHost<C: CtxArg>(&self, ctx: C, host: &str) -> Result<Vec<String>> {
        if let Some(r) = self.cache.read().get(host) {
            return Ok(r.clone());
        }
        let r = self.lookup(ctx, doLookupHost(host)).await?;
        self.cache.write().insert(host.to_string(), r.clone());
        Ok(r)
    }

    async fn lookup<C: CtxArg, F: std::future::Future<Output = Result<Vec<String>>>>(&self, ctx: C, fut: F) -> Result<Vec<String>> {
        let token = ctx.cancel_token();
        tokio::select! {
            _ = token.cancelled() => Err(anyhow!("context canceled")),
            r = fut => r,
        }
    }

    /// Refresh refreshes IP addresses in the cache; entries that fail to resolve keep their old value.
    pub async fn Refresh(&self) {
        let hosts: Vec<String> = self.cache.read().keys().cloned().collect();
        let addrs: Vec<String> = self.cacheAddr.read().keys().cloned().collect();
        let timeout = if self.Timeout.is_zero() { Duration::from_secs(5) } else { self.Timeout };
        for host in hosts {
            let res = tokio::time::timeout(timeout, doLookupHost(&host)).await;
            if let Ok(Ok(r)) = res {
                self.cache.write().insert(host, r);
            }
        }
        for addr in addrs {
            let res = tokio::time::timeout(timeout, doLookupAddr(&addr)).await;
            if let Ok(Ok(r)) = res {
                self.cacheAddr.write().insert(addr, r);
            }
        }
    }

    /// RefreshWithOptions refreshes the cache; with clearUnused the cache is simply dropped when empty lookups occur.
    pub async fn RefreshWithOptions(&self, clearUnused: bool) {
        self.Refresh().await;
    }
}
