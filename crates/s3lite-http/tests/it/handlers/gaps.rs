//! The source-address paths the other handler tests leave: a disabled `X-Forwarded-For` switch, a hop budget used up
//! over several header lines, chain entries of every shape, a trust list that cannot be read and the forwarder with a
//! request that has no host to go to.
use super::policy::Policy;
use super::policy_listed::{forwarded, lines, proxied, request, upstream};
use super::src;
use crate::common::serve;
use bytes::Bytes;
use s3lite_http::internal::handlers;
use s3lite_kernel::pkg::envname;

/// The `X-Forwarded-For` switch of the environment, off for as long as it lives.
struct XffOff;

impl XffOff {
    fn new() -> XffOff {
        envname::override_var("_S3LITE_API_XFF_HEADER", Some("off"));
        XffOff
    }
}

impl Drop for XffOff {
    fn drop(&mut self) {
        envname::drop_override("_S3LITE_API_XFF_HEADER");
    }
}

#[test]
fn a_disabled_forwarded_for_switch_leaves_the_other_headers_in_the_default_policy() {
    let (_p, verdict) = Policy::set("");
    verdict.unwrap();
    let _off = XffOff::new();
    let req = request("192.0.2.1:1", &[("X-Forwarded-For", "6.6.6.6"), ("X-Real-IP", "198.51.100.1")]);
    assert_eq!(src::get_source_ip(&req), "198.51.100.1");
    assert_eq!(src::get_source_ip(&request("192.0.2.1:1", &[("X-Forwarded-For", "6.6.6.6")])), "192.0.2.1");
}

#[test]
fn a_disabled_forwarded_for_switch_leaves_the_other_headers_in_a_policy_with_a_list() {
    let (_p, verdict) = Policy::set("10.0.0.0/8");
    verdict.unwrap();
    let _off = XffOff::new();
    let listed = request("10.0.0.2:1", &[("X-Forwarded-For", "6.6.6.6"), ("X-Real-IP", "198.51.100.2")]);
    assert_eq!(src::get_source_ip(&listed), "198.51.100.2");
}

#[test]
fn a_hop_budget_that_is_used_up_on_one_line_ends_the_walk_before_the_next_line() {
    let (_p, verdict) = Policy::set("10.0.0.0/8");
    verdict.unwrap();
    let spent = vec!["10.0.0.1"; 100].join(", ");
    let req = request("10.0.0.2:1", &[("X-Forwarded-For", "198.51.100.3"), ("X-Forwarded-For", &spent)]);
    assert_eq!(src::get_source_ip(&req), "10.0.0.2", "the claim before the spent budget is out of reach");
}

#[test]
fn chain_entries_of_every_shape_are_read_from_the_right() {
    let (_p, verdict) = Policy::set("10.0.0.0/8");
    verdict.unwrap();
    let single_lines = request("10.0.0.2:1", &[("X-Forwarded-For", "10.0.0.1"), ("X-Forwarded-For", "198.51.100.7")]);
    assert_eq!(src::get_source_ip(&single_lines), "198.51.100.7");
    let unknown = request("10.0.0.2:1", &[("X-Forwarded-For", "198.51.100.8, unknown")]);
    assert_eq!(src::get_source_ip(&unknown), "198.51.100.8", "a name is no address and is stepped over");
    let blank = request("10.0.0.2:1", &[("X-Forwarded-For", "198.51.100.9, ")]);
    assert_eq!(src::get_source_ip(&blank), "198.51.100.9");
    let by_only = request("10.0.0.2:1", &[("Forwarded", "by=1.2.3.4")]);
    assert_eq!(src::get_source_ip(&by_only), "10.0.0.2");
}

#[test]
fn a_peer_that_is_no_address_may_not_forward() {
    let (_p, verdict) = Policy::set("10.0.0.0/8");
    verdict.unwrap();
    for remote in ["", "not an address"] {
        let req = request(remote, &[("X-Forwarded-For", "6.6.6.6")]);
        assert!(!src::trusts_forwarded_headers(&req), "{remote:?}");
        assert_ne!(src::get_source_ip(&req), "6.6.6.6");
    }
}

#[test]
fn a_trust_list_that_cannot_be_read_closes_the_server() {
    let (_p, verdict) = Policy::set("env://127.0.0.1:1/never");
    let error = verdict.unwrap_err().to_string();
    assert!(error.contains("could not be read"), "{error}");
    assert_eq!(handlers::SourceTrust::from_env().0.policy(), handlers::SourceIPTrust::TrustNoPeer);
}

#[test]
fn the_default_trust_for_a_request_head_that_came_from_no_server_is_to_believe_any_peer() {
    assert_eq!(handlers::SourceTrust::any_peer().policy(), handlers::SourceIPTrust::TrustAnyPeer);
}

#[test]
fn host_and_port_splitting_refuses_unbalanced_brackets() {
    for text in ["[::1", "a[b:80", "a]b:80", "h:1]", "[::1]x"] {
        assert_eq!(handlers::net_split_host_port(text), None, "{text}");
    }
}

#[tokio::test]
async fn a_request_without_a_host_cannot_be_forwarded_and_a_port_less_host_keeps_the_default_port() {
    let forwarder = handlers::new_forwarder(handlers::Forwarder::default());
    let request = http::Request::builder().method("GET").uri("/relative").body(Bytes::new()).unwrap();
    assert_eq!(forwarded(&forwarder, request).await.status().as_u16(), 502);

    let (_srv, address) = serve(upstream()).await;
    let passing = handlers::new_forwarder(handlers::Forwarder { pass_host: true, ..Default::default() });
    let no_host_header = http::Request::builder().method("GET").uri(format!("http://{address}/obj")).body(Bytes::new()).unwrap();
    let got = lines(&forwarded(&passing, no_host_header).await);
    assert_eq!(got[5], format!("X-Forwarded-Host={address}"), "the authority of the target stands in for the Host header");
    let empty_port = lines(&forwarded(&passing, proxied(address, "203.0.113.5:4444", &[("Host", "example.com:")])).await);
    assert_eq!(empty_port[4], "X-Forwarded-Port=80");
}
