//! LDAP `srv_record_name`: the DNS SRV client behind `Config::Connect` (DOS-83) against the real Go resolver.
//! tests/fixtures/go_dnssrv/cases.json is produced by scripts/gen_go_dnssrv.sh (tests/fixtures/go_dnssrv/gen/main.go): the
//! answers and error texts of Go's `net.Resolver.LookupSRV` for scripted DNS replies; a UDP stub replays the same replies here.
//! The other tests cover what the Go fixture cannot: the TCP fallback, several servers, timeouts, retries, search lists
//! and broken replies.
use crate::dnsstub::{
    Rec, answer, dead_udp_server, encode_name, logged_stub, reply, srv_rr, stub, truncating_stub,
    udp_server, udp_socket_without_tcp,
};
use s3lite_ldap::pkg::ldap::dns_srv::{DnsConf, lookup_srv_with, SRV};
use std::time::Duration;

fn conf(server: String) -> DnsConf {
    DnsConf { servers: vec![server], search: Vec::new(), ndots: 1, timeout: Duration::from_secs(2), attempts: 1 }
}

fn lookup(dns_conf: &DnsConf) -> anyhow::Result<(String, Vec<SRV>)> {
    lookup_srv_with(dns_conf, "ldap", "tcp", "example.com")
}

#[test]
fn srv_records_are_ordered_by_priority() {
    let test_stub = stub(vec![(20, 1, 389, "b.example.com.".into()), (10, 1, 636, "a.example.com.".into()), (30, 5, 389, "c.example.com.".into())], 0);
    let (cname, addrs) = lookup_srv_with(&conf(test_stub), "ldaps", "tcp", "example.com").unwrap();
    assert_eq!(cname, "_ldaps._tcp.example.com.");
    let test_addrs: Vec<_> = addrs.iter().map(|addr| (addr.priority, addr.target.as_str(), addr.port)).collect();
    assert_eq!(test_addrs, vec![(10, "a.example.com.", 636), (20, "b.example.com.", 389), (30, "c.example.com.", 389)]);
}

#[test]
fn nxdomain_is_no_such_host() {
    let test_stub = stub(Vec::new(), 3);
    let error = lookup_srv_with(&conf(test_stub.clone()), "ldap", "tcp", "nx.example.com").unwrap_err();
    assert_eq!(error.to_string(), format!("lookup _ldap._tcp.nx.example.com on {}: no such host", test_stub));
}

#[test]
fn name_list_follows_ndots_and_search() {
    let dns_conf = DnsConf { servers: vec![], search: vec!["corp.".into(), "lan.".into()], ndots: 1, timeout: Duration::from_secs(1), attempts: 1 };
    assert_eq!(dns_conf.name_list("a.b"), vec!["a.b.", "a.b.corp.", "a.b.lan."]);
    assert_eq!(dns_conf.name_list("a"), vec!["a.corp.", "a.lan.", "a."]);
    assert_eq!(dns_conf.name_list("a.b."), vec!["a.b."]);
    assert!(dns_conf.name_list(&"x".repeat(255)).is_empty(), "too long for a DNS name");
    assert!(dns_conf.name_list(&"x".repeat(254)).is_empty(), "254 bytes without the root dot are too long too");
    let rooted = format!("{}.", "x".repeat(253));
    assert_eq!(dns_conf.name_list(&rooted), vec![rooted.clone()], "253 bytes plus the root dot are fine");
    let long = "y".repeat(249);
    assert_eq!(dns_conf.name_list(&long), vec![format!("{}.lan.", long), format!("{}.", long)], "a suffix that makes the name too long is skipped");
}

#[test]
fn resolv_conf_parsing() {
    let dns_conf = DnsConf::parse("nameserver 10.0.0.1\nnameserver ::1\nsearch a.com b.com\noptions ndots:2 timeout:3 attempts:4\n", "h");
    assert_eq!(dns_conf.servers, vec!["10.0.0.1:53", "[::1]:53"]);
    assert_eq!((dns_conf.ndots, dns_conf.attempts, dns_conf.timeout), (2, 4, Duration::from_secs(3)));
    assert_eq!(dns_conf.search, vec!["a.com.", "b.com."]);
}

#[test]
fn resolv_conf_defaults_and_limits() {
    let dns_conf = DnsConf::parse("", "host.corp.example");
    assert_eq!(dns_conf.servers, vec!["127.0.0.1:53", "[::1]:53"]);
    assert_eq!((dns_conf.ndots, dns_conf.attempts, dns_conf.timeout), (1, 2, Duration::from_secs(5)));
    assert_eq!(dns_conf.search, vec!["corp.example."], "the domain part of the host name");
    assert!(DnsConf::parse("", "bare").search.is_empty());
    assert!(DnsConf::parse("", "trailingdot.").search.is_empty());

    let dns_conf = DnsConf::parse("nameserver 1.1.1.1\nnameserver 2.2.2.2\nnameserver 3.3.3.3\nnameserver 4.4.4.4\nnameserver\n# comment\n", "h");
    assert_eq!(dns_conf.servers, vec!["1.1.1.1:53", "2.2.2.2:53", "3.3.3.3:53"], "at most three servers");

    let dns_conf = DnsConf::parse("domain first.example\nsearch ignored.example\ndomain last.example.\n", "h");
    assert_eq!(dns_conf.search, vec!["last.example."], "the last of domain / search wins");
    let dns_conf = DnsConf::parse("domain\nsearch\n", "h");
    assert!(dns_conf.search.is_empty());

    let dns_conf = DnsConf::parse("options ndots:99 timeout:99 attempts:0\n", "h");
    assert_eq!((dns_conf.ndots, dns_conf.timeout, dns_conf.attempts), (15, Duration::from_secs(30), 1), "clamped like Go");
    let dns_conf = DnsConf::parse("options ndots:x timeout:x attempts:x debug rotate\noptions timeout:0\n", "h");
    assert_eq!((dns_conf.ndots, dns_conf.timeout, dns_conf.attempts), (1, Duration::from_secs(1), 2), "garbage keeps the defaults, 0 becomes 1");
}

// the real Go resolver's answers for scripted DNS replies (tests/fixtures/go_dnssrv/cases.json, scripts/gen_go_dnssrv.sh)
#[test]
fn matches_the_go_resolver() {
    let fx: serde_json::Value = serde_json::from_str(include_str!("../fixtures/go_dnssrv/cases.json")).unwrap();
    for case in fx.as_array().unwrap() {
        let recs = case["recs"].as_array().cloned().unwrap_or_default();
        let recs: Vec<_> = recs
            .iter()
            .map(|record| (record["Prio"].as_u64().unwrap() as u16, record["Weight"].as_u64().unwrap() as u16, record["Port"].as_u64().unwrap() as u16, record["Target"].as_str().unwrap().to_string()))
            .collect();
        let server = stub(recs, case["rcode"].as_u64().unwrap() as u8);
        let got = lookup_srv_with(&conf(server.clone()), "ldap", "tcp", "example.com");
        let name = case["name"].as_str().unwrap();
        match got {
            Ok((cname, addrs)) => {
                assert_eq!(case["err"].as_str().unwrap(), "", "{}", name);
                assert_eq!(cname, case["cname"].as_str().unwrap(), "{}", name);
                let mut have: Vec<_> = addrs.iter().map(|addr| (addr.priority, addr.target.clone(), addr.port, addr.weight)).collect();
                have.sort();
                let mut want: Vec<_> = case["records"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|record| (record["prio"].as_u64().unwrap() as u16, record["target"].as_str().unwrap().to_string(), record["port"].as_u64().unwrap() as u16, record["weight"].as_u64().unwrap() as u16))
                    .collect();
                want.sort();
                assert_eq!(have, want, "{}", name);
            }
            Err(error) => assert_eq!(error.to_string().replace(&server, "<server>"), case["err"].as_str().unwrap(), "{}", name),
        }
    }
}

#[test]
fn weights_shuffle_inside_a_priority_but_never_across() {
    let recs: Vec<Rec> = (0..6).map(|i| (10, 5, 1000 + i, format!("h{}.example.com.", i))).chain([(5, 1, 1, "first.example.com.".into()), (20, 0, 2, "last.example.com.".into())]).collect();
    let test_stub = stub(recs, 0);
    let mut seen_orders = std::collections::HashSet::new();
    for _ in 0..20 {
        let (_, addrs) = lookup(&conf(test_stub.clone())).unwrap();
        assert_eq!(addrs.len(), 8);
        assert_eq!(addrs[0].target, "first.example.com.", "lower priority first");
        assert_eq!(addrs[7].target, "last.example.com.");
        let mut mid: Vec<u16> = addrs[1..7].iter().map(|addr| addr.port).collect();
        seen_orders.insert(mid.clone());
        mid.sort();
        assert_eq!(mid, (1000..1006).collect::<Vec<u16>>(), "a permutation of the same six records");
    }
    assert!(seen_orders.len() > 1, "equal weights are ordered randomly (20 draws of 720 orders)");
    // all weights zero: still a permutation
    let test_stub = stub((0..4).map(|i| (1, 0, 2000 + i, format!("z{}.example.com.", i))).collect(), 0);
    let (_, addrs) = lookup(&conf(test_stub)).unwrap();
    let mut ports: Vec<u16> = addrs.iter().map(|addr| addr.port).collect();
    ports.sort();
    assert_eq!(ports, vec![2000, 2001, 2002, 2003]);
}

#[test]
fn truncated_udp_answers_are_repeated_over_tcp() {
    let test_truncating_stub = truncating_stub(vec![(1, 1, 389, "ldap1.example.com.".into())]);
    let (cname, addrs) = lookup(&conf(test_truncating_stub)).unwrap();
    assert_eq!(cname, "_ldap._tcp.example.com.");
    assert_eq!(addrs, vec![SRV { target: "ldap1.example.com.".into(), port: 389, priority: 1, weight: 1 }]);
    // the TCP side is gone: the connection error is reported
    let udp = udp_socket_without_tcp();
    let address = udp.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 512];
        while let Ok((n, from)) = udp.recv_from(&mut buffer) {
            let mut test_answer = answer(&buffer[..n], &[], 0);
            test_answer[2] |= 0x02;
            let _ = udp.send_to(&test_answer, from);
        }
    });
    let error = lookup(&conf(address.clone())).unwrap_err();
    assert_eq!(error.to_string(), format!("lookup _ldap._tcp.example.com on {}: connection refused", address));
}

#[test]
fn servers_are_tried_in_order() {
    let good = stub(vec![(1, 1, 389, "ok.example.com.".into())], 0);
    // a server that does not answer correctly, one that refuses, then a good one
    let wrong_id = udp_server(|query| {
        let mut test_answer = answer(query, &[], 0);
        test_answer[0] ^= 0xff;
        Some(test_answer)
    });
    let servfail = stub(vec![], 2);
    let short = udp_server(|_| Some(vec![1, 2, 3]));
    let mut dns_conf = conf(wrong_id.clone());
    dns_conf.servers = vec![wrong_id, servfail, short, dead_udp_server(), good];
    let (_, addrs) = lookup(&dns_conf).unwrap();
    assert_eq!(addrs[0].target, "ok.example.com.");

    // NXDOMAIN is final: later servers are not asked
    let nx = stub(vec![], 3);
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let a2 = asked.clone();
    let second = udp_server(move |query| {
        a2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(answer(query, &[], 0))
    });
    let mut dns_conf = conf(nx.clone());
    dns_conf.servers = vec![nx.clone(), second];
    let error = lookup(&dns_conf).unwrap_err();
    assert_eq!(error.to_string(), format!("lookup _ldap._tcp.example.com on {}: no such host", nx));
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn failures_name_the_last_server_and_reason() {
    let wrong_id = udp_server(|query| {
        let mut test_answer = answer(query, &[], 0);
        test_answer[1] ^= 0xff;
        Some(test_answer)
    });
    let error = lookup(&conf(wrong_id.clone())).unwrap_err();
    assert_eq!(error.to_string(), format!("lookup _ldap._tcp.example.com on {}: server misbehaving", wrong_id));
    let servfail = stub(vec![], 2);
    let error = lookup(&conf(servfail.clone())).unwrap_err();
    assert_eq!(error.to_string(), format!("lookup _ldap._tcp.example.com on {}: server misbehaving", servfail));
    let dead = dead_udp_server();
    let error = lookup(&conf(dead.clone())).unwrap_err();
    assert_eq!(error.to_string(), format!("lookup _ldap._tcp.example.com on {}: connection refused", dead));

    let silent = udp_server(|_| None);
    let mut dns_conf = conf(silent.clone());
    dns_conf.timeout = Duration::from_millis(150);
    let test_now = std::time::Instant::now();
    let error = lookup(&dns_conf).unwrap_err();
    assert_eq!(error.to_string(), format!("lookup _ldap._tcp.example.com on {}: i/o timeout", silent));
    assert!(test_now.elapsed() >= Duration::from_millis(140), "{:?}", test_now.elapsed());

    let error = lookup(&DnsConf { servers: vec![], search: vec![], ndots: 1, timeout: Duration::from_secs(1), attempts: 1 }).unwrap_err();
    assert_eq!(error.to_string(), "lookup _ldap._tcp.example.com: no such host", "no server at all");
    let mut dns_conf = conf("not-an-address".into());
    dns_conf.attempts = 1;
    let error = lookup(&dns_conf).unwrap_err();
    assert!(error.to_string().starts_with("lookup _ldap._tcp.example.com on not-an-address: "), "{}", error);
}

#[test]
fn attempts_and_search_list_drive_the_queries() {
    let (dns_addr, log) = logged_stub(vec![], 2);
    let mut dns_conf = conf(dns_addr);
    dns_conf.attempts = 3;
    dns_conf.search = vec!["corp.".into()];
    let _ = lookup_srv_with(&dns_conf, "", "", "host").unwrap_err();
    let asked = log.lock().unwrap().clone();
    // "host" has no dot (ndots 1): the search domain first, the bare name last, three attempts each
    assert_eq!(asked, vec!["host.corp."; 3].into_iter().chain(vec!["host."; 3]).map(String::from).collect::<Vec<_>>());

    // with an empty service/proto the name is looked up as it is; otherwise it gets the _service._proto prefix
    let (dns_addr, log) = logged_stub(vec![(1, 1, 389, "t.example.com.".into())], 0);
    let dns_conf = conf(dns_addr);
    assert_eq!(lookup_srv_with(&dns_conf, "", "", "plain.example.com").unwrap().0, "plain.example.com.");
    assert_eq!(lookup_srv_with(&dns_conf, "ldaps", "tcp", "example.com").unwrap().0, "_ldaps._tcp.example.com.");
    assert_eq!(log.lock().unwrap().clone(), vec!["plain.example.com.", "_ldaps._tcp.example.com."]);
}

#[test]
fn unusable_names_are_reported() {
    let test_stub = stub(vec![], 0);
    let long_label = "x".repeat(64);
    for name in [long_label.as_str(), "a..b"] {
        let error = lookup_srv_with(&conf(test_stub.clone()), "ldap", "tcp", name).unwrap_err();
        assert!(error.to_string().contains(&format!("on {}: invalid domain name", test_stub)), "{:?}: {}", name, error);
    }
}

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
