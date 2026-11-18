//! PORT OF go-src/internal/config/trustedproxies.go (104 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use ipnet::IpNet;
use std::net::IpAddr;

/// TrustedProxies is an allow-list of peer addresses whose forwarded headers may
/// be believed. The zero value trusts nobody, which is the safe default: a
/// request whose peer is not on the list is attributed to the peer itself rather
/// than to whatever address the request claims.
#[derive(Debug, Clone, Default)]
pub struct TrustedProxies(pub Vec<IpNet>);

/// ParseTrustedProxies parses a list of IP addresses and CIDR blocks separated by
/// commas, semicolons or whitespace. A bare address is widened to a single-host
/// prefix. what names the setting being parsed and is used in error messages.
///
/// Catch-all prefixes are rejected rather than accepted, because a list
/// containing 0.0.0.0/0 or ::/0 trusts every peer and so silently reinstates the
/// behavior the allow-list exists to prevent.
pub fn parse_trusted_proxies(value: &str, what: &str) -> Result<TrustedProxies> {
    let fields: Vec<&str> = value
        .split(|character: char| matches!(character, ',' | ';' | ' ' | '\n' | '\r' | '\t'))
        .filter(|part| !part.is_empty())
        .collect();
    if fields.len() == 0 {
        return Ok(TrustedProxies::default());
    }

    let mut prefixes = TrustedProxies(Vec::with_capacity(fields.len()));
    for field in fields.iter() {
        if let Ok(prefix) = field.parse::<IpNet>() {
            let masked = prefix.trunc();
            if masked.prefix_len() == 0 {
                return Err(errorf(format!("{} {:?} is too broad", what, field)).into());
            }
            prefixes.0.push(masked);
            continue;
        }

        let Ok(address) = field.parse::<IpAddr>() else {
            return Err(errorf(format!("invalid {} {:?}", what, field)).into());
        };
        let mut bits = 32;
        if address.is_ipv6() {
            bits = 128;
        }
        prefixes.0.push(IpNet::new(address, bits).unwrap());
    }

    Ok(prefixes)
}

impl TrustedProxies {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Contains reports whether ip is covered by the allow-list. ip must already be a
    /// bare address; anything that does not parse is not trusted.
    ///
    /// Matching is deliberately literal. An entry written in IPv4-mapped form
    /// (::ffff:192.168.1.10) is a 128-bit prefix and will not match a peer presenting
    /// as 192.168.1.10, because netip.Prefix.Contains is false across differing
    /// widths - so such an entry is accepted and then matches nothing. Rewriting
    /// those entries to the IPv4 prefix they denote was tried and reverted: callers
    /// already reduce the address through net.ParseIP(...).String() before arriving
    /// here, which collapses the mapped form anyway, so the rewrite reached no real
    /// request and served only to change what this shared function means for the
    /// LDAP STS allow-list that was using it first. Write entries in plain form.
    pub fn includes(&self, ip: &str) -> bool {
        let trusted_proxies = self;
        if trusted_proxies.0.len() == 0 {
            return false;
        }

        let Ok(address) = ip.parse::<IpAddr>() else {
            return false;
        };

        for prefix in trusted_proxies.0.iter() {
            if prefix.contains(&address) {
                return true;
            }
        }
        false
    }
}
