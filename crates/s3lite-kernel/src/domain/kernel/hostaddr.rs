//! Host and IP address helpers: ordering of local addresses for display, IP-literal detection and the process-wide
//! DNS cache. Moved down from the root `cmd::net` stem (W3 relocation R1); the parts of that stem that need the logger,
//! the config errors or the `StringSet` of the S3 client live in `s3lite-types` (`reloc::hostnet`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::domain::kernel::net;
use once_cell::sync::Lazy;
use s3lite_gostd::vendor::dnscache;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

/// The process-wide caching DNS resolver (5 s lookup timeout).
pub static globalDNSCache: Lazy<Arc<dnscache::Resolver>> = Lazy::new(|| {
    Arc::new(dnscache::Resolver {
        Timeout: Duration::from_secs(5),
        ..Default::default()
    })
});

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
        ipTo4(a).unwrap()[3] > ipTo4(b).unwrap()[3]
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

#[cfg(test)]
mod tests {
    use super::*;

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

    // Known bug (inherited from the Go port): the comparison unwraps `ipTo4`, which is `None` for a native IPv6
    // address, so `sortIPs` panics when two or more native IPv6 addresses are sorted. Callers only pass `localIP4`.
    // This test pins today's behaviour; fixing it must flip the test.
    #[test]
    #[should_panic]
    fn sort_ips_panics_on_native_ipv6_addresses_known_bug() {
        let _ = sortIPs(vec!["2001:db8::1".into(), "2001:db8::2".into()]);
    }
}
