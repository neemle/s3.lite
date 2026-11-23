use crate::prelude::Error;
use std::net::IpAddr;
use std::sync::LazyLock;
use regex::Regex;
use crate::internal::config;
use crate::pkg::env;
use crate::internal::handlers::proxy::constants::{FORWARDED, FOR_REGEX, PROTO_REGEX, X_FORWARDED_FOR, X_FORWARDED_PROTO, X_FORWARDED_SCHEME, X_REAL_IP};
use crate::internal::handlers::proxy::source_req::SourceReq;

pub(crate) fn remote_addr(source_request: &SourceReq<'_>) -> String {
    source_request.remote.to_string()
}

pub(crate) fn has_tls(source_request: &SourceReq<'_>) -> bool {
    source_request.tls
}

pub(crate) fn req_host(source_request: &SourceReq<'_>) -> String {
    let host = hdr_get(source_request, "Host");
    if host != "" {
        return host;
    }
    source_request.host.to_string()
}

// r.Header.Get(k): the first value of the header
pub(crate) fn hdr_get(source_request: &SourceReq<'_>, key: &str) -> String {
    source_request.headers.get(key).map(|header_value| String::from_utf8_lossy(header_value.as_bytes()).into_owned()).unwrap_or_default()
}

// r.Header.Values(k)
pub(crate) fn hdr_values(source_request: &SourceReq<'_>, key: &str) -> Vec<String> {
    source_request.headers.get_all(key).iter().map(|header_value| String::from_utf8_lossy(header_value.as_bytes()).into_owned()).collect()
}

// net.SplitHostPort: Some((host, port)) on success, None on error.
pub fn net_split_host_port(hostport: &str) -> Option<(String, String)> {
    if hostport.starts_with('[') {
        let end = hostport.find(']')?;
        let host = &hostport[1..end];
        let rest = &hostport[end + 1..];
        if !rest.starts_with(':') {
            return None; // missing port / unexpected
        }
        let port = &rest[1..];
        if port.contains(':') {
            return None;
        }
        return Some((host.to_string(), port.to_string()));
    }
    let i = hostport.rfind(':')?; // missing port
    let host = &hostport[..i];
    if host.contains(':') || host.contains('[') || host.contains(']') {
        return None; // too many colons / unexpected bracket
    }
    let port = &hostport[i + 1..];
    if port.contains('[') || port.contains(']') {
        return None;
    }
    Some((host.to_string(), port.to_string()))
}

// net.ParseIP(s).String()
pub(crate) fn net_parse_ip(text: &str) -> Option<IpAddr> {
    text.parse::<IpAddr>().ok()
}

pub(crate) fn ip_string(ip: &IpAddr) -> String {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => v6.to_string(),
        },
        v4 => v4.to_string(),
    }
}

// GetSourceScheme retrieves the scheme from the X-Forwarded-Proto and RFC7239
// Forwarded headers (in that order).
pub fn get_source_scheme(source_request: &SourceReq<'_>) -> String {
    // Retrieve the scheme from X-Forwarded-Proto.
    for name in [X_FORWARDED_PROTO, X_FORWARDED_SCHEME] {
        let proto = hdr_get(source_request, name);
        if proto != "" {
            return proto.to_lowercase();
        }
    }
    forwarded_scheme(&hdr_get(source_request, FORWARDED))
}

// The scheme an RFC 7239 Forwarded header names, "" when it names none.
//
// match should contain at least two elements if the protocol was
// specified in the Forwarded header. The first element will always be
// the 'for=', which we ignore, subsequently we proceed to look for
// 'proto=' which should precede right after `for=` if not
// we simply ignore the values and return empty. This is in line
// with the approach we took for returning first ip from multiple
// params.
fn forwarded_scheme(forwarded: &str) -> String {
    let Some(captures) = FOR_REGEX.captures(forwarded).filter(|captures| captures.len() > 1) else {
        return String::new();
    };
    let rest = captures.get(2).map(|rest| rest.as_str()).unwrap_or("");
    match PROTO_REGEX.captures(rest) {
        Some(proto) if proto.len() > 1 => proto.get(2).unwrap().as_str().to_lowercase(),
        _ => String::new(),
    }
}

// GetSourceIPFromHeaders retrieves the client address a request claims to come
// from, or the empty string when no claim may be believed and the caller should
// fall back to the TCP peer.
//
// SECURITY CONTRACT. The value returned here becomes aws:SourceIp and the audit
// log's client address, so whoever controls it controls both IP-based policy
// decisions and the attribution of every logged action. Which of the three
// interchangeable source-address headers - X-Forwarded-For, X-Real-IP, RFC 7239
// Forwarded - a client sends is irrelevant; they are equally forgeable, so the
// trust decision is taken over all three at once by EnvTrustedProxies:
//
//   - Unset (default). Any peer may set the headers, and the left-most
//     X-Forwarded-For entry wins. aws:SourceIp is then only as trustworthy as
//     the network: any client that can open a connection to the API port can
//     name its own address. An IpAddress condition is not enforceable under this
//     mode unless every route to the port passes through a proxy that overwrites
//     all three headers. Note that the stock nginx recipe,
//     proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for, appends
//     rather than overwrites, and so leaves a client-supplied entry in the
//     left-most position where this mode will read it.
//
//   - TrustNoProxies. No header is believed; the source address is always the
//     TCP peer.
//
//   - A list of addresses and CIDR blocks. Headers are believed only when the
//     TCP peer is on the allow-list, and the chains are read right-to-left. This
//     is the only mode under which aws:SourceIp is enforceable against a client
//     with direct network access.
//
// EnvXFFHeader is not one of these modes. It suppresses parsing of
// X-Forwarded-For within whichever mode is in force, leaving X-Real-IP and
// Forwarded honored, so it cannot stop a client naming its own address - a
// client refused one header simply sends another. It is kept at its upstream
// meaning rather than widened into a trust switch, because widening it would
// change what an already-deployed setting resolves to; TrustNoProxies is the
// setting that means what it says.
//
// The scheme headers are deliberately not covered: GetSourceScheme feeds the
// Location URL rather than a policy decision, and suppressing it would hand
// http:// URLs to every deployment terminating TLS at a proxy.
pub(crate) fn get_source_ip_from_headers(source_request: &SourceReq<'_>) -> String {
    source_request.trust.source_ip_from_headers(source_request)
}

// Only grab the first (client) address. Note that '192.168.0.1,
// 10.1.1.1' is a valid key for X-Forwarded-For where addresses after
// the first may represent forwarding proxies earlier in the chain.
pub(super) fn first_forwarded_for(source_request: &SourceReq<'_>) -> String {
    let forwarded_for = hdr_get(source_request, X_FORWARDED_FOR);
    let end = forwarded_for.find(", ").unwrap_or(forwarded_for.len());
    forwarded_for[..end].to_string()
}

// The address of X-Real-IP, else the first `for=` of the Forwarded header.
pub(super) fn real_ip_or_forwarded(source_request: &SourceReq<'_>) -> String {
    // X-Real-IP should only contain one IP address (the client making the
    // request).
    let real_ip = hdr_get(source_request, X_REAL_IP);
    if real_ip != "" {
        return real_ip;
    }
    // match should contain at least two elements if the protocol was
    // specified in the Forwarded header. The first element will always be
    // the 'for=' capture, which we ignore. In the case of multiple IP
    // addresses (for=8.8.8.8, 8.8.4.4, 172.16.1.20 is valid) we only
    // extract the first, which should be the client IP.
    match FOR_REGEX.captures(&hdr_get(source_request, FORWARDED)) {
        // IPv6 addresses in Forwarded headers are quoted-strings. We strip
        // these quotes.
        Some(captures) if captures.len() > 1 => captures.get(1).unwrap().as_str().trim_matches('"').to_string(),
        _ => String::new(),
    }
}

// lastValue returns the final line of a repeated header. X-Real-IP carries no
// chain to walk, so where a client's line and a proxy's line both survive, the
// later one is the one added closer to this server.
pub(crate) fn last_value(values: &[String]) -> String {
    if values.len() == 0 {
        return String::new();
    }
    values[values.len() - 1].clone()
}

// forwardedForAddr reads the for= address out of one RFC 7239 Forwarded element.
pub(crate) fn forwarded_for_addr(element: &str) -> String {
    let captures = match FOR_REGEX.captures(element) {
        None => return String::new(),
        Some(captures) => captures,
    };
    if captures.len() <= 1 {
        return String::new();
    }
    canonical_source_ip(captures.get(1).unwrap().as_str().trim_matches('"'))
}

// canonicalSourceIP reduces one chain element to a bare IP address, or to the
// empty string when it does not hold one. Ports, brackets and surrounding space
// are stripped. Values an allow-list cannot reason about - a hostname, or an
// RFC 7239 obfuscated identifier such as for=_gazonk - are discarded rather than
// passed on, since a trust decision cannot be made about them.
pub fn canonical_source_ip(address: &str) -> String {
    let mut address = address.trim().to_string();
    if address == "" {
        return String::new();
    }
    if let Some((host, _)) = net_split_host_port(&address) {
        address = host;
    }
    let address = address.strip_prefix('[').unwrap_or(&address).to_string();
    let mut address = address.strip_suffix(']').unwrap_or(&address).to_string();
    // A link-local peer arrives with a zone ("fe80::1%eth0"), which net.ParseIP
    // rejects outright - so without this the address resolves to nothing and the
    // peer could never be a configured proxy.
    if let Some(zone) = address.find('%') {
        address = address[..zone].to_string();
    }
    if let Some(ip) = net_parse_ip(&address) {
        return ip_string(&ip);
    }
    String::new()
}

// TrustsForwardedHeaders reports whether the source-address headers already
// present on a request may be believed. The node-to-node forwarder uses this to
// decide whether to relay what it received or overwrite it.
pub fn trusts_forwarded_headers(source_request: &SourceReq<'_>) -> bool {
    source_request.trust.trusts_forwarded_headers(source_request)
}

// GetSourceIPRaw retrieves the IP from the request headers
// and falls back to r.RemoteAddr when necessary.
// however returns without bracketing.
pub fn get_source_ip_raw(source_request: &SourceReq<'_>) -> String {
    let mut address = get_source_ip_from_headers(source_request);
    if address == "" {
        address = remote_addr(source_request);
    }

    // Default to remote address if headers not set.
    let raddr = net_split_host_port(&address).map(|(host, _)| host).unwrap_or_default();
    if raddr == "" {
        return address;
    }
    raddr
}
