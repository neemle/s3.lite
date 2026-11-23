use crate::dnsstub::*;
use s3lite_ldap::pkg::ldap::dns_srv::{DnsConf, SRV, lookup_srv_with};
use std::time::Duration;
use crate::dns_srv::conf_are::{conf, lookup};

#[test]
fn replies_with_bad_names_are_rejected() {
    for target in ["has space.example.com.", "10.0.0.1.", "-lead.example.com.", "trail-.example.com.", &format!("{}.example.com.", "x".repeat(64))] {
        let dns_addr = stub(vec![(1, 1, 389, target.to_string())], 0);
        let error = lookup(&conf(dns_addr)).unwrap_err();
        assert_eq!(error.to_string(), "lookup example.com: DNS response contained records which contain invalid names", "{}", target);
    }
    // accepted: underscores, hyphens inside, digits mixed with letters, the root
    for target in ["_x-y.example.com.", "a1.example.com.", "a-b.example.com.", "."] {
        let dns_addr = stub(vec![(1, 1, 389, target.to_string())], 0);
        assert_eq!(lookup(&conf(dns_addr)).unwrap().1[0].target, target);
    }
    // an owner name that is not a domain name
    let dns_addr = udp_server(|query| {
        let mut rr = vec![];
        rr.extend(encode_name("bad name."));
        rr.extend_from_slice(&[0, 33, 0, 1, 0, 0, 0, 60]);
        let mut reader = vec![0, 1, 0, 1, 1, 133];
        reader.extend(encode_name("ok.example.com."));
        rr.extend_from_slice(&(reader.len() as u16).to_be_bytes());
        rr.extend(reader);
        Some(reply(query, 0, &[rr]))
    });
    let error = lookup(&conf(dns_addr)).unwrap_err();
    assert_eq!(error.to_string(), "lookup example.com: SRV header name is invalid");
}

#[test]
fn replies_are_parsed_defensively() {
    // every prefix of a good reply is an error or a valid answer, never a crash; cut-off ones are misbehaving servers
    let full = {
        let query = [vec![0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0], encode_name("_ldap._tcp.example.com."), vec![0, 33, 0, 1]].concat();
        reply(&query, 0, &[srv_rr(1, 2, 389, "a.example.com."), srv_rr(1, 2, 636, "b.example.com.")])
    };
    for cut in 0..full.len() {
        let truncated = full[..cut].to_vec();
        let test_udp_server = udp_server(move |query| {
            let mut test_part = truncated.clone();
            if test_part.len() >= 2 {
                test_part[0] = query[0];
                test_part[1] = query[1];
            }
            Some(test_part)
        });
        let result = std::panic::catch_unwind(|| lookup(&conf(test_udp_server)));
        assert!(result.is_ok(), "a reply cut at {} bytes must not panic", cut);
    }

    // a reply that has no SRV record in the answer section is "no such host"
    let test_udp_server = udp_server(|query| {
        let cname = [vec![0xc0, 0x0c, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2], vec![0xc0, 0x0c]].concat();
        Some(reply(query, 0, &[cname]))
    });
    let error = lookup(&conf(test_udp_server.clone())).unwrap_err();
    assert_eq!(error.to_string(), format!("lookup _ldap._tcp.example.com on {}: no such host", test_udp_server));

    // a CNAME before the SRV records is skipped over
    let test_udp_server = udp_server(|query| {
        let cname = [vec![0xc0, 0x0c, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2], vec![0xc0, 0x0c]].concat();
        Some(reply(query, 0, &[cname, srv_rr(1, 1, 389, "x.example.com.")]))
    });
    assert_eq!(lookup(&conf(test_udp_server)).unwrap().1[0].port, 389);

    // an owner name made of compression pointers that point at each other
    let test_udp_server = udp_server(|query| {
        let at = query.len();
        let mut result = reply(query, 0, &[]);
        result[7] = 1;
        result.extend_from_slice(&[0xc0, at as u8, 0, 33, 0, 1, 0, 0, 0, 60, 0, 0]); // the owner points at itself
        Some(result)
    });
    let error = lookup(&conf(test_udp_server)).unwrap_err();
    assert!(error.to_string().ends_with("too many compression pointers"), "{}", error);
}

#[test]
fn unusable_servers_and_timeouts_fail_the_lookup() {
    // no port, an unusable (zero) timeout, nowhere to send to
    assert!(lookup(&conf("no-port".to_string())).is_err());
    let test_stub = stub(vec![(1, 1, 389, "ldap1.example.com.".into())], 0);
    let mut dns_conf = conf(test_stub);
    dns_conf.timeout = Duration::ZERO;
    assert!(lookup(&dns_conf).is_err());
    assert!(lookup(&conf("127.0.0.1:0".to_string())).is_err());
}

#[test]
fn an_empty_service_with_a_protocol_is_part_of_the_name() {
    let test_stub = stub(vec![(1, 1, 389, "ldap1.example.com.".into())], 0);
    let (cname, _) = lookup_srv_with(&conf(test_stub), "", "tcp", "example.com").unwrap();
    assert_eq!(cname, "_._tcp.example.com.");
}
