//! `handlers`: the source-address trust policy (`S3LITE_API_TRUSTED_PROXIES`), the X-Forwarded-* / Forwarded
//! parsing, and the reverse-proxy `Forwarder` against an in-process upstream.
use crate::common::{app, header_of, reply, serve};
use bytes::Bytes;
use s3lite_http::internal::handlers;
use s3lite_kernel::pkg::env;
use std::sync::Arc;

/// Holds the global env lock and the installed trust policy; restores "unset" when dropped.
struct Policy {
    _guard: parking_lot::MutexGuard<'static, ()>,
}

impl Policy {
    /// Installs the policy for `S3LITE_API_TRUSTED_PROXIES=value` ("" = unset) and returns it with the verdict.
    fn set(value: &str) -> (Policy, anyhow::Result<()>) {
        let guard = env::lock_set_env();
        env::set_env_on();
        if value.is_empty() {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::remove_var(handlers::ENV_TRUSTED_PROXIES) };
        } else {
            // FIXME: Audit that the environment access only happens in single-threaded code.
            unsafe { std::env::set_var(handlers::ENV_TRUSTED_PROXIES, value) };
        }
        let verdict = match handlers::SourceTrust::from_env().1 {
            Some(error) => Err(error),
            None => Ok(()),
        };
        (Policy { _guard: guard }, verdict)
    }
}

impl Drop for Policy {
    fn drop(&mut self) {
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var(handlers::ENV_TRUSTED_PROXIES) };
    }
}

/// The facts of a request the source-address helpers read.
struct Req {
    headers: http::HeaderMap,
    remote: String,
    /// The policy of the environment at the time the request was made.
    trust: handlers::SourceTrust,
}

impl Req {
    fn view(&self) -> handlers::SourceReq<'_> {
        handlers::SourceReq { headers: &self.headers, remote: &self.remote, tls: false, host: "", trust: &self.trust }
    }
}

fn request(remote: &str, headers: &[(&str, &str)]) -> Req {
    let mut map = http::HeaderMap::new();
    for (k, value) in headers {
        map.append(http::HeaderName::from_bytes(k.as_bytes()).unwrap(), http::HeaderValue::from_str(value).unwrap());
    }
    Req { headers: map, remote: remote.to_string(), trust: handlers::SourceTrust::from_env().0 }
}

/// The helpers under test, on a `Req`.
mod src {
    use super::{handlers, Req};

    pub fn get_source_ip(req: &Req) -> String {
        handlers::get_source_ip(&req.view())
    }
    pub fn get_source_ip_raw(req: &Req) -> String {
        handlers::get_source_ip_raw(&req.view())
    }
    pub fn get_source_scheme(req: &Req) -> String {
        handlers::get_source_scheme(&req.view())
    }
    pub fn trusts_forwarded_headers(req: &Req) -> bool {
        handlers::trusts_forwarded_headers(&req.view())
    }
}

#[test]
fn an_empty_policy_value_trusts_every_peer() {
    let (trust, error) = handlers::SourceTrust::lookup("");
    assert_eq!(trust.policy(), handlers::SourceIPTrust::TrustAnyPeer);
    assert!(error.is_none());
    assert!(!trust.proxies().includes("1.2.3.4"));
}

#[test]
fn none_and_off_trust_no_peer_in_any_case_and_spacing() {
    for setting in ["none", " NONE ", "off", "Off"] {
        let (trust, error) = handlers::SourceTrust::lookup(setting);
        assert_eq!(trust.policy(), handlers::SourceIPTrust::TrustNoPeer, "{setting:?}");
        assert!(error.is_none(), "{setting:?}");
    }
}

#[test]
fn a_list_of_addresses_and_blocks_trusts_listed_peers_only() {
    let (trust, error) = handlers::SourceTrust::lookup("10.0.0.0/8, 192.168.1.7");
    assert_eq!(trust.policy(), handlers::SourceIPTrust::TrustListedPeers);
    assert!(error.is_none());
    let proxies = trust.proxies();
    assert!(proxies.includes("10.2.3.4") && proxies.includes("192.168.1.7"));
    assert!(!proxies.includes("192.168.1.8") && !proxies.includes("11.0.0.1"));
}

#[test]
fn a_malformed_list_fails_closed_with_an_error() {
    for setting in ["not-an-address", "10.0.0.0/8, nonsense", ",,", " ; "] {
        let (trust, error) = handlers::SourceTrust::lookup(setting);
        assert_eq!(trust.policy(), handlers::SourceIPTrust::TrustNoPeer, "{setting:?}");
        assert!(error.is_some(), "{setting:?} must report an error");
        assert!(!trust.proxies().includes("10.1.1.1"));
    }
}

#[test]
fn configure_installs_the_policy_from_the_environment() {
    let (_p, verdict) = Policy::set("none");
    verdict.unwrap();
    let req = request("203.0.113.9:5555", &[("X-Forwarded-For", "1.2.3.4")]);
    assert!(!src::trusts_forwarded_headers(&req));
    assert_eq!(src::get_source_ip(&req), "203.0.113.9", "no header is believed");
}

#[test]
fn configure_reports_a_bad_list_and_leaves_the_server_closed() {
    let (_p, verdict) = Policy::set("bogus");
    assert!(verdict.is_err());
    let req = request("203.0.113.9:5555", &[("X-Forwarded-For", "1.2.3.4")]);
    assert_eq!(src::get_source_ip(&req), "203.0.113.9");
}

#[test]
fn default_policy_takes_the_leftmost_forwarded_for_entry() {
    let (_p, set_result) = Policy::set("");
    set_result.unwrap();
    let req = request("10.0.0.2:1000", &[("X-Forwarded-For", "198.51.100.1, 10.0.0.9")]);
    assert_eq!(src::get_source_ip(&req), "198.51.100.1");
    assert!(src::trusts_forwarded_headers(&req));
}

#[test]
fn default_policy_falls_back_to_real_ip_then_rfc7239_then_the_peer() {
    let (_p, value) = Policy::set("");
    value.unwrap();
    let real = request("10.0.0.2:1", &[("X-Real-IP", "198.51.100.7")]);
    assert_eq!(src::get_source_ip(&real), "198.51.100.7");
    let fwd = request("10.0.0.2:1", &[("Forwarded", "for=198.51.100.8;proto=https, for=10.0.0.1")]);
    assert_eq!(src::get_source_ip(&fwd), "198.51.100.8");
    let quoted = request("10.0.0.2:1", &[("Forwarded", "for=\"2001:db8::5\"")]);
    assert_eq!(src::get_source_ip(&quoted), "[2001:db8::5]", "IPv6 comes back in brackets, quotes stripped");
    let none = request("10.0.0.2:1", &[]);
    assert_eq!(src::get_source_ip(&none), "10.0.0.2");
}

#[test]
fn ipv6_peers_are_bracketed_and_raw_form_is_not() {
    let (_p, set_result) = Policy::set("");
    set_result.unwrap();
    let req = request("[2001:db8::1]:9000", &[]);
    assert_eq!(src::get_source_ip(&req), "[2001:db8::1]");
    assert_eq!(src::get_source_ip_raw(&req), "2001:db8::1");
}

#[test]
fn a_peer_without_a_port_is_returned_as_is() {
    let (_p, set_result) = Policy::set("");
    set_result.unwrap();
    assert_eq!(src::get_source_ip_raw(&request("10.1.1.1", &[])), "10.1.1.1");
}

#[test]
fn listed_policy_ignores_headers_from_unlisted_peers() {
    let (_p, set_result) = Policy::set("10.0.0.0/8");
    set_result.unwrap();
    let req = request("192.0.2.50:4000", &[("X-Forwarded-For", "6.6.6.6"), ("X-Real-IP", "7.7.7.7")]);
    assert!(!src::trusts_forwarded_headers(&req));
    assert_eq!(src::get_source_ip(&req), "192.0.2.50");
}

#[test]
fn listed_policy_reads_the_chain_right_to_left_and_skips_trusted_hops() {
    let (_p, set_result) = Policy::set("10.0.0.0/8");
    set_result.unwrap();
    // the client claims 6.6.6.6 at the left, the real client 198.51.100.4 was appended by the proxy at 10.0.0.1
    let req = request("10.0.0.2:4000", &[("X-Forwarded-For", "6.6.6.6, 198.51.100.4, 10.0.0.1")]);
    assert!(src::trusts_forwarded_headers(&req));
    assert_eq!(src::get_source_ip(&req), "198.51.100.4", "a forged left-most entry must not win");
}

#[test]
fn listed_policy_trusts_loopback_peers() {
    let (_p, set_result) = Policy::set("10.0.0.0/8");
    set_result.unwrap();
    let req = request("127.0.0.1:4000", &[("X-Real-IP", "198.51.100.9")]);
    assert_eq!(src::get_source_ip(&req), "198.51.100.9");
}

#[test]
fn listed_policy_uses_the_last_real_ip_value_and_rfc7239_hops() {
    let (_p, set_result) = Policy::set("10.0.0.0/8");
    set_result.unwrap();
    let real = request("10.0.0.2:1", &[("X-Real-IP", "1.1.1.1"), ("X-Real-IP", "198.51.100.10")]);
    assert_eq!(src::get_source_ip(&real), "198.51.100.10");
    let fwd = request("10.0.0.2:1", &[("Forwarded", "for=6.6.6.6, for=198.51.100.11, for=10.0.0.3")]);
    assert_eq!(src::get_source_ip(&fwd), "198.51.100.11");
}

#[test]
fn listed_policy_gives_up_after_the_hop_budget() {
    let (_p, set_result) = Policy::set("10.0.0.0/8");
    set_result.unwrap();
    let chain = format!("9.9.9.9{}", ", 10.0.0.1".repeat(150));
    let req = request("10.0.0.2:1", &[("X-Forwarded-For", &chain)]);
    assert_eq!(src::get_source_ip(&req), "10.0.0.2", "an unreadable chain falls back to the peer, never to the claim");
}

#[test]
fn canonical_source_ips() {
    assert_eq!(handlers::canonical_source_ip("1.2.3.4:80"), "1.2.3.4");
    assert_eq!(handlers::canonical_source_ip("[2001:db8::1]:443"), "2001:db8::1");
    assert_eq!(handlers::canonical_source_ip("[2001:db8::1]"), "2001:db8::1");
    assert_eq!(handlers::canonical_source_ip("fe80::1%eth0"), "fe80::1");
    assert_eq!(handlers::canonical_source_ip("::ffff:1.2.3.4"), "1.2.3.4");
    assert_eq!(handlers::canonical_source_ip(" 5.6.7.8 "), "5.6.7.8");
    assert_eq!(handlers::canonical_source_ip("unknown"), "");
    assert_eq!(handlers::canonical_source_ip(""), "");
}

#[test]
fn split_host_port_follows_net_split_host_port() {
    assert_eq!(handlers::net_split_host_port("a:1"), Some(("a".into(), "1".into())));
    assert_eq!(handlers::net_split_host_port("[::1]:80"), Some(("::1".into(), "80".into())));
    assert_eq!(handlers::net_split_host_port("a"), None);
    assert_eq!(handlers::net_split_host_port("::1"), None);
    assert_eq!(handlers::net_split_host_port("[::1]"), None);
    assert_eq!(handlers::net_split_host_port("[::1]x:1"), None);
}

#[test]
fn the_scheme_comes_from_the_forwarding_headers_in_order() {
    assert_eq!(src::get_source_scheme(&request("a:1", &[("X-Forwarded-Proto", "HTTPS")])), "https");
    assert_eq!(src::get_source_scheme(&request("a:1", &[("X-Forwarded-Scheme", "Http")])), "http");
    assert_eq!(src::get_source_scheme(&request("a:1", &[("Forwarded", "for=1.2.3.4;proto=https")])), "https");
    assert_eq!(src::get_source_scheme(&request("a:1", &[("Forwarded", "for=1.2.3.4")])), "");
    assert_eq!(src::get_source_scheme(&request("a:1", &[])), "");
    let both = request("a:1", &[("X-Forwarded-Proto", "http"), ("Forwarded", "for=1.2.3.4;proto=https")]);
    assert_eq!(src::get_source_scheme(&both), "http", "X-Forwarded-Proto wins over Forwarded");
}

// ---------------------------------------------------------------------------------------------------------------
// Forwarder
// ---------------------------------------------------------------------------------------------------------------

fn upstream() -> axum::Router {
    app(|request| async move {
        let seen: Vec<String> = ["Host", "X-Real-IP", "X-Forwarded-Proto", "X-Forwarded-Port", "X-Forwarded-Host", "X-Custom"]
            .iter()
            .map(|k| format!("{k}={}", header_of(&request, k)))
            .collect();
        reply(200, &format!("{} {}?{}\n{}", request.method(), request.uri().path(), request.uri().query().unwrap_or(""), seen.join("\n")))
    })
}

fn proxied(address: std::net::SocketAddr, peer: &str, headers: &[(&str, &str)]) -> http::Request<Bytes> {
    let mut uri = http::Request::builder().method("POST").uri(format!("http://{address}/obj/a?x=1"));
    for (k, value) in headers {
        uri = uri.header(*k, *value);
    }
    let mut req = uri.body(Bytes::from_static(b"body")).unwrap();
    req.extensions_mut().insert(handlers::RemoteAddr(peer.to_string()));
    req
}

fn lines(resp: &http::Response<Bytes>) -> Vec<String> {
    String::from_utf8_lossy(resp.body()).lines().map(String::from).collect()
}

#[tokio::test]
async fn the_forwarder_relays_the_request_and_adds_the_forwarding_headers() {
    let (_p, set_result) = Policy::set("");
    set_result.unwrap();
    let (_srv, address) = serve(upstream()).await;
    let f = handlers::new_forwarder(handlers::Forwarder::default());
    let response = f.serve_http(proxied(address, "203.0.113.5:4444", &[("X-Custom", "keep")])).await;
    assert_eq!(response.status(), 200);
    let got = lines(&response);
    assert_eq!(got[0], "POST /obj/a?x=1");
    assert_eq!(got[1], format!("Host={address}"), "the upstream authority replaces the Host header");
    assert_eq!(got[2], "X-Real-IP=203.0.113.5");
    assert_eq!(got[3], "X-Forwarded-Proto=http");
    assert_eq!(got[4], format!("X-Forwarded-Port={}", address.port()));
    assert_eq!(got[5], format!("X-Forwarded-Host={address}"));
    assert_eq!(got[6], "X-Custom=keep");
}

#[tokio::test]
async fn an_existing_real_ip_is_kept_when_forwarded_headers_are_trusted() {
    let (_p, set_result) = Policy::set("");
    set_result.unwrap();
    let (_srv, address) = serve(upstream()).await;
    let f = handlers::new_forwarder(handlers::Forwarder::default());
    let response = f.serve_http(proxied(address, "203.0.113.5:4444", &[("X-Real-IP", "198.51.100.2")])).await;
    assert_eq!(lines(&response)[2], "X-Real-IP=198.51.100.2");
}

#[tokio::test]
async fn an_untrusted_client_cannot_inject_a_real_ip() {
    let (_p, set_result) = Policy::set("none");
    set_result.unwrap();
    let (_srv, address) = serve(upstream()).await;
    let f = handlers::new_forwarder(handlers::Forwarder { source_trust: Arc::new(handlers::SourceTrust::from_env().0), ..Default::default() });
    let response = f.serve_http(proxied(address, "203.0.113.5:4444", &[("X-Real-IP", "6.6.6.6")])).await;
    assert_eq!(lines(&response)[2], "X-Real-IP=203.0.113.5", "the claim is replaced by the TCP peer");
}

#[tokio::test]
async fn pass_host_keeps_the_original_host_header() {
    let (_p, set_result) = Policy::set("");
    set_result.unwrap();
    let (_srv, address) = serve(upstream()).await;
    let f = handlers::new_forwarder(handlers::Forwarder { pass_host: true, ..Default::default() });
    let response = f.serve_http(proxied(address, "203.0.113.5:1", &[("Host", "public.example:8443")])).await;
    assert_eq!(lines(&response)[1], "Host=public.example:8443");
}

#[tokio::test]
async fn a_dead_upstream_is_a_502_reported_to_the_logger() {
    let dead = {
        let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        tcp_listener.local_addr().unwrap()
    };
    let logged = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
    let sink = logged.clone();
    let f = handlers::new_forwarder(handlers::Forwarder { logger: Some(Arc::new(move |log_entry| sink.lock().push(log_entry.to_string()))), ..Default::default() });
    let response = f.serve_http(proxied(dead, "203.0.113.5:1", &[])).await;
    assert_eq!(response.status(), 502);
    assert_eq!(logged.lock().len(), 1);
}

#[tokio::test]
async fn a_custom_error_handler_decides_the_answer() {
    let dead = {
        let tcp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        tcp_listener.local_addr().unwrap()
    };
    let eh: handlers::ForwarderErrorHandler = Arc::new(|_req, _err| http::Response::builder().status(504).body(Bytes::from_static(b"custom")).unwrap());
    let f = handlers::new_forwarder(handlers::Forwarder { error_handler: Some(eh), ..Default::default() });
    let resp = f.serve_http(proxied(dead, "203.0.113.5:1", &[])).await;
    assert_eq!((resp.status().as_u16(), resp.body().as_ref()), (504, &b"custom"[..]));
}

#[test]
fn ipv6_zones_are_dropped_from_client_addresses() {
    assert_eq!(handlers::ipv6fix("fe80::1%eth0"), "fe80::1");
    assert_eq!(handlers::ipv6fix("10.0.0.1"), "10.0.0.1");
}

#[tokio::test]
async fn a_dead_upstream_without_a_logger_is_still_a_502() {
    let dead = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap()
    };
    let forwarder = handlers::new_forwarder(handlers::Forwarder::default());
    let resp = forwarder.serve_http(proxied(dead, "203.0.113.5:1", &[])).await;
    assert_eq!(resp.status().as_u16(), 502);
}

#[tokio::test]
async fn a_forwarder_given_its_own_client_keeps_it() {
    let (_srv, address) = serve(upstream()).await;
    let forwarder = handlers::new_forwarder(handlers::Forwarder { round_tripper: Some(reqwest::Client::new()), ..Default::default() });
    assert_eq!(forwarder.serve_http(proxied(address, "203.0.113.5:4444", &[])).await.status(), 200);
}

#[tokio::test]
async fn a_request_without_peer_and_without_host_gets_only_the_headers_it_can_justify() {
    let (_srv, address) = serve(upstream()).await;
    let forwarder = handlers::new_forwarder(handlers::Forwarder::default());
    let request = http::Request::builder().method("GET").uri(format!("http://{address}/obj")).body(Bytes::new()).unwrap();
    let got = lines(&forwarder.serve_http(request).await);
    assert_eq!(got[2], "X-Real-IP=", "no peer address, no real ip");
    assert_eq!(got[3], "X-Forwarded-Proto=http");
}

#[tokio::test]
async fn a_tls_request_is_forwarded_as_https_and_an_authority_form_target_keeps_its_own() {
    let (_srv, address) = serve(upstream()).await;
    let forwarder = handlers::new_forwarder(handlers::Forwarder::default());
    let mut secure = proxied(address, "203.0.113.5:4444", &[]);
    secure.extensions_mut().insert(handlers::TlsInfo);
    let got = lines(&forwarder.serve_http(secure).await);
    assert_eq!(got[3], "X-Forwarded-Proto=https");

    let mut connect = http::Request::builder().method("CONNECT").uri("example.com:443").body(Bytes::new()).unwrap();
    connect.extensions_mut().insert(handlers::RemoteAddr("203.0.113.5:4444".to_string()));
    let answer = forwarder.serve_http(connect).await;
    assert_eq!(answer.status().as_u16(), 502, "nothing listens behind an authority-form target");
}

#[tokio::test]
async fn the_forwarded_port_follows_the_host_and_the_scheme() {
    let (_srv, address) = serve(upstream()).await;
    let forwarder = handlers::new_forwarder(handlers::Forwarder { pass_host: true, ..Default::default() });
    let plain = lines(&forwarder.serve_http(proxied(address, "203.0.113.5:4444", &[("Host", "example.com")])).await);
    assert_eq!(plain[4], "X-Forwarded-Port=80");
    assert_eq!(plain[5], "X-Forwarded-Host=example.com");
    let mut secure = proxied(address, "203.0.113.5:4444", &[("Host", "example.com")]);
    secure.extensions_mut().insert(handlers::TlsInfo);
    assert_eq!(lines(&forwarder.serve_http(secure).await)[4], "X-Forwarded-Port=443");
    let with_port = lines(&forwarder.serve_http(proxied(address, "203.0.113.5:4444", &[("Host", "example.com:8443")])).await);
    assert_eq!(with_port[4], "X-Forwarded-Port=8443");
}

#[test]
fn host_and_port_splitting_refuses_what_net_split_host_port_refuses() {
    assert_eq!(handlers::net_split_host_port("[::1]:9000"), Some(("::1".to_string(), "9000".to_string())));
    assert_eq!(handlers::net_split_host_port("host:9000"), Some(("host".to_string(), "9000".to_string())));
    for bad in ["[::1]", "[::1]9000", "[::1]:90:00", "no-port", "a:b:c", "[a]b:1", "host:[1]", "host]:1"] {
        assert_eq!(handlers::net_split_host_port(bad), None, "{bad}");
    }
}
