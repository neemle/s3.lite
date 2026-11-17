//! Host and IP address helpers: ordering of local addresses for display, IP-literal detection and the process-wide
//! DNS cache. Moved down from the root `cmd::net` stem (W3 relocation R1); the parts of that stem that need the logger,
//! the config errors or the `StringSet` of the S3 client live in `s3lite-types` (`reloc::hostnet`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::domain::kernel::net;
use std::sync::LazyLock;
use anyhow::{anyhow, Result};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

/// A DNS cache: the addresses of a host name are resolved once and served from memory until `refresh` resolves every
/// cached name again (a name that fails to resolve keeps its previous addresses).
pub struct DnsCache {
    timeout: Duration,
    hosts: RwLock<HashMap<String, Vec<String>>>,
}

impl DnsCache {
    pub fn new(timeout: Duration) -> DnsCache {
        DnsCache { timeout, hosts: RwLock::new(HashMap::new()) }
    }

    /// The (distinct) addresses of `host`, cached; a lookup takes at most the cache timeout.
    pub async fn lookup_host(&self, host: &str) -> Result<Vec<String>> {
        self.lookup_host_within(host, self.timeout).await
    }

    /// Like `lookup_host` with a timeout of the caller's choice.
    pub async fn lookup_host_within(&self, host: &str, timeout: Duration) -> Result<Vec<String>> {
        if let Some(addrs) = self.hosts.read().get(host) {
            return Ok(addrs.clone());
        }
        let addrs = resolve(host, timeout).await?;
        self.hosts.write().insert(host.to_string(), addrs.clone());
        Ok(addrs)
    }

    /// Resolves every cached name again.
    pub async fn refresh(&self) {
        let names: Vec<String> = self.hosts.read().keys().cloned().collect();
        for name in names {
            if let Ok(addrs) = resolve(&name, self.timeout).await {
                self.hosts.write().insert(name, addrs);
            }
        }
    }
}

/// The system resolver (`getaddrinfo`) is a blocking call. Inside a tokio runtime it runs on the blocking pool (bounded
/// by `timeout`); with no runtime at all (a library caller, a plain `#[test]`, `s3lite_rt::block_on` on a park executor)
/// it runs on the calling thread, because there is no reactor to starve. `tokio::net::lookup_host` and
/// `tokio::time::timeout` panic in that case ("no reactor running").
async fn lookup_blocking(host: &str, timeout: Duration) -> Result<Vec<std::net::SocketAddr>> {
    use std::net::ToSocketAddrs;
    let owned = host.to_string();
    let run = move || (owned.as_str(), 0u16).to_socket_addrs().map(|it| it.collect::<Vec<_>>());
    match tokio::runtime::Handle::try_current() {
        Ok(h) => {
            let task = tokio::time::timeout(timeout, h.spawn_blocking(run));
            Ok(task.await.map_err(|_| anyhow!("lookup {}: timeout", host))???)
        }
        Err(_) => Ok(run()?),
    }
}

async fn resolve(host: &str, timeout: Duration) -> Result<Vec<String>> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![ip.to_string()]);
    }
    let mut out: Vec<String> = Vec::new();
    for a in lookup_blocking(host, timeout).await? {
        let ip = a.ip().to_string();
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    Ok(out)
}

/// The process-wide caching DNS resolver (5 s lookup timeout).
pub static globalDNSCache: LazyLock<Arc<DnsCache>> = LazyLock::new(|| Arc::new(DnsCache::new(Duration::from_secs(5))));

// To4 - returns the 4 byte form of an IPv4 (or IPv4-mapped) address.
pub fn ipTo4(ip: &IpAddr) -> Option<[u8; 4]> {
    match ip {
        IpAddr::V4(v4) => Some(v4.octets()),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(|v| v.octets()),
    }
}

/// sortIPs - sort ips based on higher octets.
/// The logic to sort by last octet is implemented to
/// prefer CIDRs with higher octets, this in-turn skips the
/// localhost/loopback address to be not preferred as the
/// first ip on the list. Subsequently this list helps us print
/// a user friendly message with appropriate values.
/// Last byte of the address (IPv4 or IPv6): the sort key of `sortIPs`.
fn lastOctet(ip: &IpAddr) -> u8 {
    match ip {
        IpAddr::V4(v4) => v4.octets()[3],
        IpAddr::V6(v6) => v6.octets()[15],
    }
}

pub fn sortIPs(ipList: Vec<String>) -> Vec<String> {
    if ipList.len() == 1 {
        return ipList;
    }

    let mut ipV4s: Vec<IpAddr> = Vec::new();
    let mut nonIPs: Vec<String> = Vec::new();
    for ip in &ipList {
        let nip = ip.parse::<IpAddr>().ok();
        if let Some(nip) = nip {
            ipV4s.push(nip);
        } else {
            nonIPs.push(ip.clone());
        }
    }

    // sort.Slice less function
    let less = |a: &IpAddr, b: &IpAddr| -> bool {
        // This case is needed when all ips in the list
        // have same last octets, Following just ensures that
        // 127.0.0.1 is moved to the end of the list.
        if a.is_loopback() {
            return false;
        }
        if b.is_loopback() {
            return true;
        }
        lastOctet(a) > lastOctet(b)
    };
    ipV4s.sort_by(|a, b| {
        if less(a, b) {
            std::cmp::Ordering::Less
        } else if less(b, a) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });

    let mut ips: Vec<String> = Vec::new();
    for ip in &ipV4s {
        ips.push(ip.to_string());
    }

    let mut out = nonIPs;
    out.extend(ips);
    out
}

/// isHostIP - helper for validating if the provided arg is an ip address.
pub fn isHostIP(ipAddress: &str) -> bool {
    let mut host = match net::split_host_port(ipAddress) {
        Ok((host, _)) => host.to_string(),
        Err(_) => ipAddress.to_string(),
    };
    // Strip off IPv6 zone information.
    if let Some(i) = host.find("%") {
        host = host[..i].to_string();
    }
    host.parse::<IpAddr>().is_ok()
}

// isDomainName reports whether s is a usable DNS name the way miekg/dns IsDomainName is liberal about it: only
// the label lengths (1..=63 bytes) and the packed length (at most 256 bytes) are checked; "." is the root.
pub fn isDomainName(s: &str) -> bool {
    let name = s.strip_suffix('.').unwrap_or(s);
    if name.is_empty() {
        return true;
    }
    let mut packed = 0;
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        packed += 1 + label.len();
    }
    packed <= 256
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_dns_cache_resolves_literals_and_names_and_serves_repeats_from_memory() {
        let c = DnsCache::new(Duration::from_secs(5));
        assert_eq!(c.lookup_host("10.1.2.3").await.unwrap(), vec!["10.1.2.3"]);
        let first = c.lookup_host("localhost").await.unwrap();
        assert!(first.iter().any(|a| a == "127.0.0.1" || a == "::1"), "{:?}", first);
        assert_eq!(c.lookup_host("localhost").await.unwrap(), first);
        c.refresh().await;
        assert_eq!(c.lookup_host("localhost").await.unwrap().len(), first.len());
        assert!(c.lookup_host("no-such-host.invalid").await.is_err());
    }

    #[test]
    fn the_dns_cache_resolves_without_any_tokio_runtime() {
        let c = DnsCache::new(Duration::from_secs(5));
        let ips = futures::executor::block_on(c.lookup_host("localhost")).expect("localhost resolves");
        assert!(ips.iter().any(|a| a == "127.0.0.1" || a == "::1"), "{:?}", ips);
        assert_eq!(futures::executor::block_on(c.lookup_host("localhost")).unwrap(), ips);
        assert!(futures::executor::block_on(c.lookup_host("no-such-host.invalid")).is_err());
    }

    #[test]
    fn is_host_ip_accepts_literals_with_port_and_zone() {
        assert!(isHostIP("127.0.0.1"));
        assert!(isHostIP("127.0.0.1:9000"));
        assert!(isHostIP("::1"));
        assert!(isHostIP("[fe80::1%eth0]:9000"));
        assert!(!isHostIP("localhost"));
        assert!(!isHostIP("example.com:9000"));
    }

    #[test]
    fn sort_ips_prefers_higher_last_octet_and_puts_loopback_last() {
        let got = sortIPs(vec!["127.0.0.1".into(), "192.168.1.5".into(), "10.0.0.20".into()]);
        assert_eq!(got, vec!["10.0.0.20", "192.168.1.5", "127.0.0.1"]);
        assert_eq!(sortIPs(vec!["only".into()]), vec!["only"]);
    }

    #[test]
    fn sort_ips_keeps_non_ip_entries_first() {
        let got = sortIPs(vec!["10.0.0.1".into(), "node-a".into(), "10.0.0.9".into()]);
        assert_eq!(got, vec!["node-a", "10.0.0.9", "10.0.0.1"]);
    }

    #[test]
    fn sort_ips_orders_native_ipv6_addresses_by_last_byte_instead_of_panicking() {
        let got = sortIPs(vec!["2001:db8::1".into(), "2001:db8::2".into(), "::1".into()]);
        assert_eq!(got, vec!["2001:db8::2", "2001:db8::1", "::1"]);
    }
}
