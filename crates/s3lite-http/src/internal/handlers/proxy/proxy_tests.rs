use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_kernel::pkg::{env, envname};

use super::constants::{ENV_XFF_HEADER, MAX_FORWARDED_HOPS};
use super::ip_forwarded::get_source_ip_from_headers;
use super::*;

fn request<'a>(headers: &'a HeaderMap, remote: &'a str, trust: &'a SourceTrust) -> SourceReq<'a> {
    SourceReq { headers, remote, tls: false, host: "storage.example", trust }
}

fn headers(entries: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for &(name, value) in entries {
        map.append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    map
}

fn policy(value: &str) -> SourceTrust {
    let (trust, error) = SourceTrust::lookup(value);
    assert!(error.is_none(), "{error:?}");
    trust
}

#[test]
fn trust_settings_preserve_the_compatibility_default_and_close_on_errors() {
    assert_eq!(SourceTrust::any_peer().policy(), SourceIPTrust::TrustAnyPeer);
    assert_eq!(policy("  ").policy(), SourceIPTrust::TrustAnyPeer);
    for no_peer in ["none", " OFF "] {
        let trust = policy(no_peer);
        assert_eq!(trust.policy(), SourceIPTrust::TrustNoPeer);
        assert_eq!(trust.proxies().len(), 0);
    }
    for (value, diagnostic) in [("; ,", "names no proxy"), ("0.0.0.0/0", "too broad")] {
        let (trust, error) = SourceTrust::lookup(value);
        assert_eq!(trust.policy(), SourceIPTrust::TrustNoPeer);
        assert!(error.unwrap().to_string().contains(diagnostic));
    }
    let trust = policy("192.0.2.4; 2001:db8::4");
    assert_eq!(trust.policy(), SourceIPTrust::TrustListedPeers);
    assert_eq!(trust.proxies().len(), 2);
}

#[test]
fn direct_requests_use_the_socket_peer_under_the_configured_allow_list() {
    let trust = policy("192.0.2.4");
    let incoming = headers(&[
        ("X-Forwarded-For", "198.51.100.5"),
        ("X-Real-IP", "198.51.100.6"),
        ("Forwarded", "for=198.51.100.7"),
    ]);
    let direct = request(&incoming, "[2001:db8::10]:42109", &trust);
    assert!(!trusts_forwarded_headers(&direct));
    assert_eq!(get_source_ip_from_headers(&direct), "");
    assert_eq!(get_source_ip_raw(&direct), "2001:db8::10");
    assert_eq!(get_source_ip(&direct), "[2001:db8::10]");
    assert!(!trusts_forwarded_headers(&request(&incoming, "", &trust)));
    let trust = policy("none");
    let local = request(&incoming, "127.0.0.1:44321", &trust);
    assert!(!trusts_forwarded_headers(&local));
    assert_eq!(get_source_ip(&local), "127.0.0.1");
}

#[test]
fn forwarding_chains_walk_back_through_repeated_headers_and_listed_hops() {
    let trust = policy("192.0.2.4, 192.0.2.5");
    let incoming = headers(&[
        ("X-Forwarded-For", "198.51.100.6, 192.0.2.5"),
        ("X-Forwarded-For", "192.0.2.4"),
        ("X-Real-IP", "198.51.100.7"),
    ]);
    let proxied = request(&incoming, "192.0.2.4:42109", &trust);
    assert!(trusts_forwarded_headers(&proxied));
    assert_eq!(get_source_ip(&proxied), "198.51.100.6");
    let local = request(&incoming, "[::1]:42109", &trust);
    assert!(trusts_forwarded_headers(&local));
    assert_eq!(get_source_ip(&local), "198.51.100.6");
}

#[test]
fn trusted_proxies_fall_back_to_real_ip_then_to_forwarded() {
    let trust = policy("192.0.2.4");
    let many = headers(&[
        ("X-Forwarded-For", "192.0.2.4, unknown"),
        ("X-Real-IP", "198.51.100.5"),
        ("X-Real-IP", "[2001:db8::6]:123"),
        ("Forwarded", "For=192.0.2.6"),
    ]);
    assert_eq!(get_source_ip(&request(&many, "192.0.2.4:9876", &trust)), "[2001:db8::6]");
    let forwarded = headers(&[("Forwarded", "for=_local, For=\"[2001:db8::7]:123\";proto=https, for=192.0.2.4")]);
    assert_eq!(get_source_ip(&request(&forwarded, "192.0.2.4:9876", &trust)), "[2001:db8::7]");
    let unusable = headers(&[("Forwarded", "by=192.0.2.4;proto=https")]);
    assert_eq!(get_source_ip(&request(&unusable, "192.0.2.4:9876", &trust)), "192.0.2.4");
}

#[test]
fn legacy_mode_prefers_the_first_forwarded_for_then_real_ip_and_forwarded() {
    let trust = SourceTrust::any_peer();
    let mut incoming = headers(&[
        ("X-Forwarded-For", "198.51.100.5, 192.0.2.4"),
        ("X-Real-IP", "198.51.100.6"),
        ("Forwarded", "For=\"[2001:db8::8]:123\";proto=https"),
    ]);
    assert!(trusts_forwarded_headers(&request(&incoming, "192.0.2.4:123", trust)));
    assert_eq!(get_source_ip(&request(&incoming, "192.0.2.4:123", trust)), "198.51.100.5");
    incoming.remove("X-Forwarded-For");
    assert_eq!(get_source_ip(&request(&incoming, "192.0.2.4:123", trust)), "198.51.100.6");
    incoming.remove("X-Real-IP");
    assert_eq!(get_source_ip(&request(&incoming, "192.0.2.4:123", trust)), "[2001:db8::8]");
    incoming.clear();
    assert_eq!(get_source_ip(&request(&incoming, "192.0.2.4:123", trust)), "192.0.2.4");
}

#[test]
fn forwarded_chain_budget_is_shared_across_header_lines() {
    let trust = policy("192.0.2.4");
    let hops = vec!["192.0.2.4"; MAX_FORWARDED_HOPS as usize].join(",");
    let incoming = headers(&[("X-Forwarded-For", "198.51.100.5"), ("X-Forwarded-For", &hops)]);
    assert_eq!(get_source_ip(&request(&incoming, "192.0.2.4:123", &trust)), "192.0.2.4");
    let one_line = format!("198.51.100.5,{hops}");
    let incoming = headers(&[("X-Forwarded-For", &one_line)]);
    assert_eq!(get_source_ip(&request(&incoming, "192.0.2.4:123", &trust)), "192.0.2.4");
    let enough = hops.split_once(',').unwrap().1;
    let incoming = headers(&[("X-Forwarded-For", "198.51.100.5"), ("X-Forwarded-For", enough)]);
    assert_eq!(get_source_ip(&request(&incoming, "192.0.2.4:123", &trust)), "198.51.100.5");
}

#[test]
fn scheme_headers_are_normalized_for_tls_terminating_proxies() {
    let trust = policy("none");
    let mut incoming = headers(&[
        ("X-Forwarded-Proto", "HTTPS"),
        ("X-Forwarded-Scheme", "HTTP"),
        ("Forwarded", "for=192.0.2.60;proto=HtTpS"),
    ]);
    assert_eq!(get_source_scheme(&request(&incoming, "192.0.2.4:123", &trust)), "https");
    incoming.remove("X-Forwarded-Proto");
    assert_eq!(get_source_scheme(&request(&incoming, "192.0.2.4:123", &trust)), "http");
    incoming.remove("X-Forwarded-Scheme");
    assert_eq!(get_source_scheme(&request(&incoming, "192.0.2.4:123", &trust)), "https");
    incoming.insert("Forwarded", HeaderValue::from_static("for=192.0.2.60;by=192.0.2.4;proto=https"));
    assert_eq!(get_source_scheme(&request(&incoming, "192.0.2.4:123", &trust)), "");
    incoming.clear();
    assert_eq!(get_source_scheme(&request(&incoming, "192.0.2.4:123", &trust)), "");
}

#[test]
fn addresses_normalize_only_ip_literals_and_respect_bracket_syntax() {
    for (address, expected) in [
        (" 192.0.2.4:443 ", "192.0.2.4"),
        ("[fe80::5%eth0]:443", "fe80::5"),
        ("[::ffff:192.0.2.4]", "192.0.2.4"),
        ("storage.example:443", ""),
        ("", ""),
    ] {
        assert_eq!(canonical_source_ip(address), expected, "{address}");
    }
    assert_eq!(net_split_host_port("[2001:db8::1]:80"), Some(("2001:db8::1".into(), "80".into())));
    assert_eq!(net_split_host_port("storage.example:"), Some(("storage.example".into(), String::new())));
    let malformed = [
        "storage.example", "[::1", "[::1]", "[::1]:80:90", "2001:db8::1", "host]:443", "hos[t:443", "host:[443",
        "host:443]",
    ];
    for malformed in malformed {
        assert_eq!(net_split_host_port(malformed), None, "{malformed}");
    }
}

struct EnvOverride(&'static str);

impl EnvOverride {
    fn set(name: &'static str, value: &str) -> Self {
        envname::override_var(name, Some(value));
        Self(name)
    }
}

impl Drop for EnvOverride {
    fn drop(&mut self) {
        envname::drop_override(self.0);
    }
}

#[test]
fn disabling_forwarded_for_preserves_the_other_source_header_inputs() {
    let _environment = env::lock_set_env();
    let _xff = EnvOverride::set(ENV_XFF_HEADER, "off");
    let incoming = headers(&[("X-Forwarded-For", "198.51.100.5"), ("X-Real-IP", "198.51.100.6")]);
    let _proxies = EnvOverride::set(ENV_TRUSTED_PROXIES, "192.0.2.4");
    let (listed, error) = SourceTrust::from_env();
    assert!(error.is_none());
    assert_eq!(get_source_ip(&request(&incoming, "192.0.2.4:123", &listed)), "198.51.100.6");
    envname::override_var(ENV_TRUSTED_PROXIES, Some(" "));
    let (legacy, error) = SourceTrust::from_env();
    assert!(error.is_none());
    assert_eq!(get_source_ip(&request(&incoming, "192.0.2.4:123", &legacy)), "198.51.100.6");
}

#[test]
fn invalid_remote_environment_settings_leave_proxy_trust_closed() {
    let _environment = env::lock_set_env();
    let _proxies = EnvOverride::set(ENV_TRUSTED_PROXIES, "env://%");
    let (trust, error) = SourceTrust::from_env();
    assert_eq!(trust.policy(), SourceIPTrust::TrustNoPeer);
    let diagnostic = error.unwrap().to_string();
    assert!(diagnostic.contains(ENV_TRUSTED_PROXIES) && diagnostic.contains("could not be read"), "{diagnostic}");
}
