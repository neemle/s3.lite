//! Host and IP address helpers: ordering of local addresses for display, IP-literal detection and the process-wide
//! DNS cache. Moved down from the root `cmd::net` stem (W3 relocation R1); the parts of that stem that need the logger,
//! the config errors or the `StringSet` of the S3 client live in `s3lite-types` (`reloc::hostnet`).
#![warn(unused_must_use)]
use crate::domain::kernel::net;
use std::sync::LazyLock;
use anyhow::Result;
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
    run_lookup(timeout, Box::new(move || (owned.as_str(), 0u16).to_socket_addrs().map(std::iter::Iterator::collect::<Vec<_>>))).await
}

/// A blocking name lookup.
type Lookup = Box<dyn FnOnce() -> std::io::Result<Vec<std::net::SocketAddr>> + Send>;

/// Runs a blocking lookup as described at `lookup_blocking`; a lookup that is still running after `timeout` fails with
/// the elapsed deadline (which `is_timeout_err` recognises).
async fn run_lookup(timeout: Duration, lookup: Lookup) -> Result<Vec<std::net::SocketAddr>> {
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => Ok(tokio::time::timeout(timeout, runtime.spawn_blocking(lookup)).await???),
        Err(_) => Ok(lookup()?),
    }
}

async fn resolve(host: &str, timeout: Duration) -> Result<Vec<String>> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![ip.to_string()]);
    }
    let mut seen = std::collections::HashSet::new();
    let addresses = lookup_blocking(host, timeout).await?;
    Ok(addresses.into_iter().map(|address| address.ip().to_string()).filter(|ip| seen.insert(ip.clone())).collect())
}

/// The process-wide caching DNS resolver (5 s lookup timeout).
pub static GLOBAL_DNS_CACHE: LazyLock<Arc<DnsCache>> = LazyLock::new(|| Arc::new(DnsCache::new(Duration::from_secs(5))));

// To4 - returns the 4 byte form of an IPv4 (or IPv4-mapped) address.
pub fn ip_to4(ip: &IpAddr) -> Option<[u8; 4]> {
    match ip {
        IpAddr::V4(v4) => Some(v4.octets()),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(|address| address.octets()),
    }
}

/// sortIPs - sort ips based on higher octets.
/// The logic to sort by last octet is implemented to
/// prefer CIDRs with higher octets, this in-turn skips the
/// localhost/loopback address to be not preferred as the
/// first ip on the list. Subsequently this list helps us print
/// a user friendly message with appropriate values.
/// Last byte of the address (IPv4 or IPv6): the sort key of `sortIPs`.
fn last_octet(ip: &IpAddr) -> u8 {
    match ip {
        IpAddr::V4(v4) => v4.octets()[3],
        IpAddr::V6(v6) => v6.octets()[15],
    }
}

/// sort.Slice less function of `sortIPs`: descending by last octet, loopback last.
fn ip_less(left: &IpAddr, right: &IpAddr) -> bool {
    // This case is needed when all ips in the list
    // have same last octets, Following just ensures that
    // 127.0.0.1 is moved to the end of the list.
    if left.is_loopback() {
        return false;
    }
    if right.is_loopback() {
        return true;
    }
    last_octet(left) > last_octet(right)
}

fn ip_ordering(left: &IpAddr, right: &IpAddr) -> std::cmp::Ordering {
    if ip_less(left, right) {
        std::cmp::Ordering::Less
    } else if ip_less(right, left) {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

pub fn sort_i_ps(ip_list: Vec<String>) -> Vec<String> {
    if ip_list.len() == 1 {
        return ip_list;
    }

    let mut ip_v4s: Vec<IpAddr> = Vec::new();
    let mut non_i_ps: Vec<String> = Vec::new();
    for ip in &ip_list {
        match ip.parse::<IpAddr>() {
            Ok(nip) => ip_v4s.push(nip),
            Err(_) => non_i_ps.push(ip.clone()),
        }
    }

    ip_v4s.sort_by(ip_ordering);

    let mut out = non_i_ps;
    out.extend(ip_v4s.iter().map(|ip| ip.to_string()));
    out
}

/// isHostIP - helper for validating if the provided arg is an ip address.
pub fn is_host_ip(ip_address: &str) -> bool {
    let mut host = match net::split_host_port(ip_address) {
        Ok((host, _)) => host.to_string(),
        Err(_) => ip_address.to_string(),
    };
    // Strip off IPv6 zone information.
    if let Some(i) = host.find('%') {
        host = host[..i].to_string();
    }
    host.parse::<IpAddr>().is_ok()
}

// isDomainName reports whether s is a usable DNS name the way miekg/dns IsDomainName is liberal about it: only
// the label lengths (1..=63 bytes) and the packed length (at most 256 bytes) are checked; "." is the root.
pub fn is_domain_name(text: &str) -> bool {
    let name = text.strip_suffix('.').unwrap_or(text);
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

    const LOOPBACK: [&str; 2] = ["127.0.0.1", "::1"];

    #[tokio::test]
    async fn a_lookup_that_is_not_finished_in_time_is_a_timeout() {
        let slow = || {
            std::thread::sleep(Duration::from_millis(300));
            Ok(Vec::new())
        };
        let error = run_lookup(Duration::from_millis(20), Box::new(slow)).await.unwrap_err();
        assert!(error.downcast_ref::<tokio::time::error::Elapsed>().is_some(), "{error}");
    }

    #[tokio::test]
    async fn a_lookup_that_panics_or_fails_is_an_error_and_a_good_one_answers() {
        let address = std::net::SocketAddr::from(([10, 1, 2, 3], 0));
        assert_eq!(run_lookup(Duration::from_secs(5), Box::new(move || Ok(vec![address]))).await.unwrap(), vec![address]);
        let failing = || Err(std::io::Error::other("no resolver"));
        assert_eq!(run_lookup(Duration::from_secs(5), Box::new(failing)).await.unwrap_err().to_string(), "no resolver");
        let panicking = || -> std::io::Result<Vec<std::net::SocketAddr>> { panic!("resolver crashed") };
        assert!(run_lookup(Duration::from_secs(5), Box::new(panicking)).await.is_err());
    }

    #[test]
    fn without_a_runtime_the_lookup_runs_on_the_calling_thread() {
        let address = std::net::SocketAddr::from(([10, 1, 2, 3], 0));
        let answer = futures::executor::block_on(run_lookup(Duration::from_secs(5), Box::new(move || Ok(vec![address]))));
        assert_eq!(answer.unwrap(), vec![address]);
        let failed = futures::executor::block_on(run_lookup(Duration::from_secs(5), Box::new(|| Err(std::io::Error::other("no resolver")))));
        assert_eq!(failed.unwrap_err().to_string(), "no resolver");
    }

    #[tokio::test]
    async fn the_dns_cache_resolves_literals_and_names_and_serves_repeats_from_memory() {
        let cache = DnsCache::new(Duration::from_secs(5));
        assert_eq!(cache.lookup_host("10.1.2.3").await.unwrap(), vec!["10.1.2.3"]);
        let first = cache.lookup_host("localhost").await.unwrap();
        assert!(first.iter().any(|address| LOOPBACK.contains(&address.as_str())), "{:?}", first);
        assert_eq!(cache.lookup_host("localhost").await.unwrap(), first);
        cache.refresh().await;
        assert_eq!(cache.lookup_host("localhost").await.unwrap().len(), first.len());
        assert!(cache.lookup_host("no-such-host.invalid").await.is_err());
    }

    #[tokio::test]
    async fn a_name_that_no_longer_resolves_keeps_its_previous_addresses() {
        let cache = DnsCache::new(Duration::from_secs(5));
        cache.hosts.write().insert("no-such-host.invalid".to_string(), vec!["10.9.8.7".to_string()]);
        cache.refresh().await;
        assert_eq!(cache.lookup_host("no-such-host.invalid").await.unwrap(), vec!["10.9.8.7"]);
    }

    #[test]
    fn the_dns_cache_resolves_without_any_tokio_runtime() {
        let cache = DnsCache::new(Duration::from_secs(5));
        let ips = futures::executor::block_on(cache.lookup_host("localhost")).expect("localhost resolves");
        assert!(ips.iter().any(|address| LOOPBACK.contains(&address.as_str())), "{:?}", ips);
        assert_eq!(futures::executor::block_on(cache.lookup_host("localhost")).unwrap(), ips);
        assert!(futures::executor::block_on(cache.lookup_host("no-such-host.invalid")).is_err());
    }

    #[test]
    fn is_host_ip_accepts_literals_with_port_and_zone() {
        assert!(is_host_ip("127.0.0.1"));
        assert!(is_host_ip("127.0.0.1:9000"));
        assert!(is_host_ip("::1"));
        assert!(is_host_ip("[fe80::1%eth0]:9000"));
        assert!(!is_host_ip("localhost"));
        assert!(!is_host_ip("example.com:9000"));
    }

    #[test]
    fn sort_ips_prefers_higher_last_octet_and_puts_loopback_last() {
        let got = sort_i_ps(vec!["127.0.0.1".into(), "192.168.1.5".into(), "10.0.0.20".into()]);
        assert_eq!(got, vec!["10.0.0.20", "192.168.1.5", "127.0.0.1"]);
        assert_eq!(sort_i_ps(vec!["only".into()]), vec!["only"]);
    }

    #[test]
    fn sort_ips_keeps_non_ip_entries_first() {
        let got = sort_i_ps(vec!["10.0.0.1".into(), "node-a".into(), "10.0.0.9".into()]);
        assert_eq!(got, vec!["node-a", "10.0.0.9", "10.0.0.1"]);
    }

    #[test]
    fn sort_ips_orders_native_ipv6_addresses_by_last_byte_instead_of_panicking() {
        let got = sort_i_ps(vec!["2001:db8::1".into(), "2001:db8::2".into(), "::1".into()]);
        assert_eq!(got, vec!["2001:db8::2", "2001:db8::1", "::1"]);
    }
}
