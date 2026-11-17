//! `handlers`: the source-address trust policy (`S3LITE_API_TRUSTED_PROXIES`), the X-Forwarded-* / Forwarded
//! parsing, and the reverse-proxy `Forwarder` against an in-process upstream.
use crate::common::{app, header_of, reply, serve};
use bytes::Bytes;
use s3lite_http::internal::handlers as h;
use s3lite_kernel::pkg::env;
use std::sync::Arc;

/// Holds the global env lock and the installed trust policy; restores "unset" when dropped.
struct Policy {
    _guard: parking_lot::MutexGuard<'static, ()>,
}

impl Policy {
    /// Installs the policy for `S3LITE_API_TRUSTED_PROXIES=value` ("" = unset) and returns it with the verdict.
    fn set(value: &str) -> (Policy, anyhow::Result<()>) {
        let guard = env::LockSetEnv();
        env::SetEnvOn();
        if value.is_empty() {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(h::EnvTrustedProxies) };
        } else {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::set_var(h::EnvTrustedProxies, value) };
        }
        let verdict = h::ConfigureSourceIPTrust();
        (Policy { _guard: guard }, verdict)
    }
}

impl Drop for Policy {
    fn drop(&mut self) {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var(h::EnvTrustedProxies) };
        let _ = h::ConfigureSourceIPTrust();
    }
}

/// The facts of a request the source-address helpers read.
struct Req {
    headers: http::HeaderMap,
    remote: String,
}

impl Req {
    fn view(&self) -> h::SourceReq<'_> {
        h::SourceReq { headers: &self.headers, remote: &self.remote, tls: false, host: "" }
    }
}

fn request(remote: &str, headers: &[(&str, &str)]) -> Req {
    let mut map = http::HeaderMap::new();
    for (k, v) in headers {
        map.append(http::HeaderName::from_bytes(k.as_bytes()).unwrap(), http::HeaderValue::from_str(v).unwrap());
    }
    Req { headers: map, remote: remote.to_string() }
}

/// The helpers under test, on a `Req`.
mod src {
    use super::{h, Req};

    pub fn GetSourceIP(r: &Req) -> String {
        h::GetSourceIP(&r.view())
    }
    pub fn GetSourceIPRaw(r: &Req) -> String {
        h::GetSourceIPRaw(&r.view())
    }
    pub fn GetSourceScheme(r: &Req) -> String {
        h::GetSourceScheme(&r.view())
    }
    pub fn TrustsForwardedHeaders(r: &Req) -> bool {
        h::TrustsForwardedHeaders(&r.view())
    }
}

#[test]
fn an_empty_policy_value_trusts_every_peer() {
    let (p, trust, err) = h::lookupSourceIPTrust("");
    assert_eq!(p, h::sourceIPTrust::trustAnyPeer);
    assert!(err.is_none());
    assert!(!trust.Contains("1.2.3.4"));
}

#[test]
fn none_and_off_trust_no_peer_in_any_case_and_spacing() {
    for v in ["none", " NONE ", "off", "Off"] {
        let (p, _, err) = h::lookupSourceIPTrust(v);
        assert_eq!(p, h::sourceIPTrust::trustNoPeer, "{v:?}");
        assert!(err.is_none(), "{v:?}");
    }
}

#[test]
fn a_list_of_addresses_and_blocks_trusts_listed_peers_only() {
    let (p, trust, err) = h::lookupSourceIPTrust("10.0.0.0/8, 192.168.1.7");
    assert_eq!(p, h::sourceIPTrust::trustListedPeers);
    assert!(err.is_none());
    assert!(trust.Contains("10.2.3.4") && trust.Contains("192.168.1.7"));
    assert!(!trust.Contains("192.168.1.8") && !trust.Contains("11.0.0.1"));
}

#[test]
fn a_malformed_list_fails_closed_with_an_error() {
    for v in ["not-an-address", "10.0.0.0/8, nonsense", ",,", " ; "] {
        let (p, trust, err) = h::lookupSourceIPTrust(v);
        assert_eq!(p, h::sourceIPTrust::trustNoPeer, "{v:?}");
        assert!(err.is_some(), "{v:?} must report an error");
        assert!(!trust.Contains("10.1.1.1"));
    }
}

#[test]
fn configure_installs_the_policy_from_the_environment() {
    let (_p, verdict) = Policy::set("none");
    verdict.unwrap();
    let r = request("203.0.113.9:5555", &[("X-Forwarded-For", "1.2.3.4")]);
    assert!(!src::TrustsForwardedHeaders(&r));
    assert_eq!(src::GetSourceIP(&r), "203.0.113.9", "no header is believed");
}

#[test]
fn configure_reports_a_bad_list_and_leaves_the_server_closed() {
    let (_p, verdict) = Policy::set("bogus");
    assert!(verdict.is_err());
    let r = request("203.0.113.9:5555", &[("X-Forwarded-For", "1.2.3.4")]);
    assert_eq!(src::GetSourceIP(&r), "203.0.113.9");
}

#[test]
fn default_policy_takes_the_leftmost_forwarded_for_entry() {
    let (_p, v) = Policy::set("");
    v.unwrap();
    let r = request("10.0.0.2:1000", &[("X-Forwarded-For", "198.51.100.1, 10.0.0.9")]);
    assert_eq!(src::GetSourceIP(&r), "198.51.100.1");
    assert!(src::TrustsForwardedHeaders(&r));
}

#[test]
fn default_policy_falls_back_to_real_ip_then_rfc7239_then_the_peer() {
    let (_p, v) = Policy::set("");
    v.unwrap();
    let real = request("10.0.0.2:1", &[("X-Real-IP", "198.51.100.7")]);
    assert_eq!(src::GetSourceIP(&real), "198.51.100.7");
    let fwd = request("10.0.0.2:1", &[("Forwarded", "for=198.51.100.8;proto=https, for=10.0.0.1")]);
    assert_eq!(src::GetSourceIP(&fwd), "198.51.100.8");
    let quoted = request("10.0.0.2:1", &[("Forwarded", "for=\"2001:db8::5\"")]);
    assert_eq!(src::GetSourceIP(&quoted), "[2001:db8::5]", "IPv6 comes back in brackets, quotes stripped");
    let none = request("10.0.0.2:1", &[]);
    assert_eq!(src::GetSourceIP(&none), "10.0.0.2");
}

#[test]
fn ipv6_peers_are_bracketed_and_raw_form_is_not() {
    let (_p, v) = Policy::set("");
    v.unwrap();
    let r = request("[2001:db8::1]:9000", &[]);
    assert_eq!(src::GetSourceIP(&r), "[2001:db8::1]");
    assert_eq!(src::GetSourceIPRaw(&r), "2001:db8::1");
}

#[test]
fn a_peer_without_a_port_is_returned_as_is() {
    let (_p, v) = Policy::set("");
    v.unwrap();
    assert_eq!(src::GetSourceIPRaw(&request("10.1.1.1", &[])), "10.1.1.1");
}

#[test]
fn listed_policy_ignores_headers_from_unlisted_peers() {
    let (_p, v) = Policy::set("10.0.0.0/8");
    v.unwrap();
    let r = request("192.0.2.50:4000", &[("X-Forwarded-For", "6.6.6.6"), ("X-Real-IP", "7.7.7.7")]);
    assert!(!src::TrustsForwardedHeaders(&r));
    assert_eq!(src::GetSourceIP(&r), "192.0.2.50");
}

#[test]
fn listed_policy_reads_the_chain_right_to_left_and_skips_trusted_hops() {
    let (_p, v) = Policy::set("10.0.0.0/8");
    v.unwrap();
    // the client claims 6.6.6.6 at the left, the real client 198.51.100.4 was appended by the proxy at 10.0.0.1
    let r = request("10.0.0.2:4000", &[("X-Forwarded-For", "6.6.6.6, 198.51.100.4, 10.0.0.1")]);
    assert!(src::TrustsForwardedHeaders(&r));
    assert_eq!(src::GetSourceIP(&r), "198.51.100.4", "a forged left-most entry must not win");
}

#[test]
fn listed_policy_trusts_loopback_peers() {
    let (_p, v) = Policy::set("10.0.0.0/8");
    v.unwrap();
    let r = request("127.0.0.1:4000", &[("X-Real-IP", "198.51.100.9")]);
    assert_eq!(src::GetSourceIP(&r), "198.51.100.9");
}

#[test]
fn listed_policy_uses_the_last_real_ip_value_and_rfc7239_hops() {
    let (_p, v) = Policy::set("10.0.0.0/8");
    v.unwrap();
    let real = request("10.0.0.2:1", &[("X-Real-IP", "1.1.1.1"), ("X-Real-IP", "198.51.100.10")]);
    assert_eq!(src::GetSourceIP(&real), "198.51.100.10");
    let fwd = request("10.0.0.2:1", &[("Forwarded", "for=6.6.6.6, for=198.51.100.11, for=10.0.0.3")]);
    assert_eq!(src::GetSourceIP(&fwd), "198.51.100.11");
}

#[test]
fn listed_policy_gives_up_after_the_hop_budget() {
    let (_p, v) = Policy::set("10.0.0.0/8");
    v.unwrap();
    let chain = format!("9.9.9.9{}", ", 10.0.0.1".repeat(150));
    let r = request("10.0.0.2:1", &[("X-Forwarded-For", &chain)]);
    assert_eq!(src::GetSourceIP(&r), "10.0.0.2", "an unreadable chain falls back to the peer, never to the claim");
}

#[test]
fn canonical_source_ips() {
    assert_eq!(h::canonicalSourceIP("1.2.3.4:80"), "1.2.3.4");
    assert_eq!(h::canonicalSourceIP("[2001:db8::1]:443"), "2001:db8::1");
    assert_eq!(h::canonicalSourceIP("[2001:db8::1]"), "2001:db8::1");
    assert_eq!(h::canonicalSourceIP("fe80::1%eth0"), "fe80::1");
    assert_eq!(h::canonicalSourceIP("::ffff:1.2.3.4"), "1.2.3.4");
    assert_eq!(h::canonicalSourceIP(" 5.6.7.8 "), "5.6.7.8");
    assert_eq!(h::canonicalSourceIP("unknown"), "");
    assert_eq!(h::canonicalSourceIP(""), "");
}

#[test]
fn split_host_port_follows_net_split_host_port() {
    assert_eq!(h::net_SplitHostPort("a:1"), Some(("a".into(), "1".into())));
    assert_eq!(h::net_SplitHostPort("[::1]:80"), Some(("::1".into(), "80".into())));
    assert_eq!(h::net_SplitHostPort("a"), None);
    assert_eq!(h::net_SplitHostPort("::1"), None);
    assert_eq!(h::net_SplitHostPort("[::1]"), None);
    assert_eq!(h::net_SplitHostPort("[::1]x:1"), None);
}

#[test]
fn the_scheme_comes_from_the_forwarding_headers_in_order() {
    assert_eq!(src::GetSourceScheme(&request("a:1", &[("X-Forwarded-Proto", "HTTPS")])), "https");
    assert_eq!(src::GetSourceScheme(&request("a:1", &[("X-Forwarded-Scheme", "Http")])), "http");
    assert_eq!(src::GetSourceScheme(&request("a:1", &[("Forwarded", "for=1.2.3.4;proto=https")])), "https");
    assert_eq!(src::GetSourceScheme(&request("a:1", &[("Forwarded", "for=1.2.3.4")])), "");
    assert_eq!(src::GetSourceScheme(&request("a:1", &[])), "");
    let both = request("a:1", &[("X-Forwarded-Proto", "http"), ("Forwarded", "for=1.2.3.4;proto=https")]);
    assert_eq!(src::GetSourceScheme(&both), "http", "X-Forwarded-Proto wins over Forwarded");
}

// ---------------------------------------------------------------------------------------------------------------
// Forwarder
// ---------------------------------------------------------------------------------------------------------------

fn upstream() -> axum::Router {
    app(|req| async move {
        let seen: Vec<String> = ["Host", "X-Real-IP", "X-Forwarded-Proto", "X-Forwarded-Port", "X-Forwarded-Host", "X-Custom"]
            .iter()
            .map(|k| format!("{k}={}", header_of(&req, k)))
            .collect();
        reply(200, &format!("{} {}?{}\n{}", req.method(), req.uri().path(), req.uri().query().unwrap_or(""), seen.join("\n")))
    })
}

fn proxied(addr: std::net::SocketAddr, peer: &str, headers: &[(&str, &str)]) -> http::Request<Bytes> {
    let mut b = http::Request::builder().method("POST").uri(format!("http://{addr}/obj/a?x=1"));
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    let mut req = b.body(Bytes::from_static(b"body")).unwrap();
    req.extensions_mut().insert(h::RemoteAddr(peer.to_string()));
    req
}

fn lines(resp: &http::Response<Bytes>) -> Vec<String> {
    String::from_utf8_lossy(resp.body()).lines().map(String::from).collect()
}

#[tokio::test]
async fn the_forwarder_relays_the_request_and_adds_the_forwarding_headers() {
    let (_p, v) = Policy::set("");
    v.unwrap();
    let (_srv, addr) = serve(upstream()).await;
    let f = h::NewForwarder(h::Forwarder::default());
    let resp = f.ServeHTTP(proxied(addr, "203.0.113.5:4444", &[("X-Custom", "keep")])).await;
    assert_eq!(resp.status(), 200);
    let got = lines(&resp);
    assert_eq!(got[0], "POST /obj/a?x=1");
    assert_eq!(got[1], format!("Host={addr}"), "the upstream authority replaces the Host header");
    assert_eq!(got[2], "X-Real-IP=203.0.113.5");
    assert_eq!(got[3], "X-Forwarded-Proto=http");
    assert_eq!(got[4], format!("X-Forwarded-Port={}", addr.port()));
    assert_eq!(got[5], format!("X-Forwarded-Host={addr}"));
    assert_eq!(got[6], "X-Custom=keep");
}

#[tokio::test]
async fn an_existing_real_ip_is_kept_when_forwarded_headers_are_trusted() {
    let (_p, v) = Policy::set("");
    v.unwrap();
    let (_srv, addr) = serve(upstream()).await;
    let f = h::NewForwarder(h::Forwarder::default());
    let resp = f.ServeHTTP(proxied(addr, "203.0.113.5:4444", &[("X-Real-IP", "198.51.100.2")])).await;
    assert_eq!(lines(&resp)[2], "X-Real-IP=198.51.100.2");
}

#[tokio::test]
async fn an_untrusted_client_cannot_inject_a_real_ip() {
    let (_p, v) = Policy::set("none");
    v.unwrap();
    let (_srv, addr) = serve(upstream()).await;
    let f = h::NewForwarder(h::Forwarder::default());
    let resp = f.ServeHTTP(proxied(addr, "203.0.113.5:4444", &[("X-Real-IP", "6.6.6.6")])).await;
    assert_eq!(lines(&resp)[2], "X-Real-IP=203.0.113.5", "the claim is replaced by the TCP peer");
}

#[tokio::test]
async fn pass_host_keeps_the_original_host_header() {
    let (_p, v) = Policy::set("");
    v.unwrap();
    let (_srv, addr) = serve(upstream()).await;
    let f = h::NewForwarder(h::Forwarder { PassHost: true, ..Default::default() });
    let resp = f.ServeHTTP(proxied(addr, "203.0.113.5:1", &[("Host", "public.example:8443")])).await;
    assert_eq!(lines(&resp)[1], "Host=public.example:8443");
}

#[tokio::test]
async fn a_dead_upstream_is_a_502_reported_to_the_logger() {
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let logged = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let sink = logged.clone();
    let f = h::NewForwarder(h::Forwarder { Logger: Some(Arc::new(move |e| sink.lock().push(e.to_string()))), ..Default::default() });
    let resp = f.ServeHTTP(proxied(dead, "203.0.113.5:1", &[])).await;
    assert_eq!(resp.status(), 502);
    assert_eq!(logged.lock().len(), 1);
}

#[tokio::test]
async fn a_custom_error_handler_decides_the_answer() {
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let eh: h::ForwarderErrorHandler = Arc::new(|_req, _err| http::Response::builder().status(504).body(Bytes::from_static(b"custom")).unwrap());
    let f = h::NewForwarder(h::Forwarder { ErrorHandler: Some(eh), ..Default::default() });
    let resp = f.ServeHTTP(proxied(dead, "203.0.113.5:1", &[])).await;
    assert_eq!((resp.status().as_u16(), resp.body().as_ref()), (504, &b"custom"[..]));
}

#[test]
fn forwarded_port_prefers_the_host_port_then_the_scheme_default() {
    let with_port = http::Request::builder().uri("http://example.com:9000/x").body(Bytes::new()).unwrap();
    assert_eq!(h::forwardedPort(Some(&with_port)), "9000");
    let plain = http::Request::builder().uri("http://example.com/x").body(Bytes::new()).unwrap();
    assert_eq!(h::forwardedPort(Some(&plain)), "80");
    assert_eq!(h::forwardedPort(None), "");
}

#[test]
fn ipv6_zones_are_dropped_from_client_addresses() {
    assert_eq!(h::ipv6fix("fe80::1%eth0"), "fe80::1");
    assert_eq!(h::ipv6fix("10.0.0.1"), "10.0.0.1");
}

#[test]
fn the_buffer_pool_hands_out_buffers_of_the_requested_size() {
    let pool = h::newBufPool(1024);
    let b = pool.Get();
    assert_eq!(b.len(), 1024);
    pool.Put(b);
    let again = pool.Get();
    assert_eq!(again.len(), 1024);
}
