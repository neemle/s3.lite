use crate::common::{app, header_of, reply, serve};
use bytes::Bytes;
use s3lite_http::internal::handlers;
use s3lite_kernel::pkg::env;
use std::sync::Arc;
use crate::handlers::policy::Policy;
use crate::handlers::policy_listed::{lines, proxied, request, upstream};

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
