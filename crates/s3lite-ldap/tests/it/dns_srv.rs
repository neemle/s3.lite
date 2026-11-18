//! LDAP `srv_record_name`: the DNS SRV client behind `Config::Connect` (DOS-83) against the real Go resolver.
//! tests/fixtures/go_dnssrv/cases.json is produced by scripts/gen_go_dnssrv.sh (tests/fixtures/go_dnssrv/gen/main.go): the
//! answers and error texts of Go's `net.Resolver.LookupSRV` for scripted DNS replies; a UDP stub replays the same replies here.
//! The other tests cover what the Go fixture cannot: the TCP fallback, several servers, timeouts, retries, search lists
//! and broken replies.
use crate::dnsstub::*;
use s3lite_ldap::pkg::ldap::dns_srv::{DnsConf, lookup_srv_with, SRV};
use std::time::Duration;

fn conf(server: String) -> DnsConf {
    DnsConf { servers: vec![server], search: Vec::new(), ndots: 1, timeout: Duration::from_secs(2), attempts: 1 }
}

fn lookup(c: &DnsConf) -> anyhow::Result<(String, Vec<SRV>)> {
    lookup_srv_with(c, "ldap", "tcp", "example.com")
}

#[test]
fn srv_records_are_ordered_by_priority() {
    let s = stub(vec![(20, 1, 389, "b.example.com.".into()), (10, 1, 636, "a.example.com.".into()), (30, 5, 389, "c.example.com.".into())], 0);
    let (cname, addrs) = lookup_srv_with(&conf(s), "ldaps", "tcp", "example.com").unwrap();
    assert_eq!(cname, "_ldaps._tcp.example.com.");
    let t: Vec<_> = addrs.iter().map(|a| (a.priority, a.target.as_str(), a.port)).collect();
    assert_eq!(t, vec![(10, "a.example.com.", 636), (20, "b.example.com.", 389), (30, "c.example.com.", 389)]);
}

#[test]
fn nxdomain_is_no_such_host() {
    let s = stub(Vec::new(), 3);
    let e = lookup_srv_with(&conf(s.clone()), "ldap", "tcp", "nx.example.com").unwrap_err();
    assert_eq!(e.to_string(), format!("lookup _ldap._tcp.nx.example.com on {}: no such host", s));
}

#[test]
fn name_list_follows_ndots_and_search() {
    let c = DnsConf { servers: vec![], search: vec!["corp.".into(), "lan.".into()], ndots: 1, timeout: Duration::from_secs(1), attempts: 1 };
    assert_eq!(c.name_list("a.b"), vec!["a.b.", "a.b.corp.", "a.b.lan."]);
    assert_eq!(c.name_list("a"), vec!["a.corp.", "a.lan.", "a."]);
    assert_eq!(c.name_list("a.b."), vec!["a.b."]);
    assert!(c.name_list(&"x".repeat(255)).is_empty(), "too long for a DNS name");
    assert!(c.name_list(&"x".repeat(254)).is_empty(), "254 bytes without the root dot are too long too");
    let rooted = format!("{}.", "x".repeat(253));
    assert_eq!(c.name_list(&rooted), vec![rooted.clone()], "253 bytes plus the root dot are fine");
    let long = "y".repeat(249);
    assert_eq!(c.name_list(&long), vec![format!("{}.lan.", long), format!("{}.", long)], "a suffix that makes the name too long is skipped");
}

#[test]
fn resolv_conf_parsing() {
    let c = DnsConf::parse("nameserver 10.0.0.1\nnameserver ::1\nsearch a.com b.com\noptions ndots:2 timeout:3 attempts:4\n", "h");
    assert_eq!(c.servers, vec!["10.0.0.1:53", "[::1]:53"]);
    assert_eq!((c.ndots, c.attempts, c.timeout), (2, 4, Duration::from_secs(3)));
    assert_eq!(c.search, vec!["a.com.", "b.com."]);
}

#[test]
fn resolv_conf_defaults_and_limits() {
    let c = DnsConf::parse("", "host.corp.example");
    assert_eq!(c.servers, vec!["127.0.0.1:53", "[::1]:53"]);
    assert_eq!((c.ndots, c.attempts, c.timeout), (1, 2, Duration::from_secs(5)));
    assert_eq!(c.search, vec!["corp.example."], "the domain part of the host name");
    assert!(DnsConf::parse("", "bare").search.is_empty());
    assert!(DnsConf::parse("", "trailingdot.").search.is_empty());

    let c = DnsConf::parse("nameserver 1.1.1.1\nnameserver 2.2.2.2\nnameserver 3.3.3.3\nnameserver 4.4.4.4\nnameserver\n# comment\n", "h");
    assert_eq!(c.servers, vec!["1.1.1.1:53", "2.2.2.2:53", "3.3.3.3:53"], "at most three servers");

    let c = DnsConf::parse("domain first.example\nsearch ignored.example\ndomain last.example.\n", "h");
    assert_eq!(c.search, vec!["last.example."], "the last of domain / search wins");
    let c = DnsConf::parse("domain\nsearch\n", "h");
    assert!(c.search.is_empty());

    let c = DnsConf::parse("options ndots:99 timeout:99 attempts:0\n", "h");
    assert_eq!((c.ndots, c.timeout, c.attempts), (15, Duration::from_secs(30), 1), "clamped like Go");
    let c = DnsConf::parse("options ndots:x timeout:x attempts:x debug rotate\noptions timeout:0\n", "h");
    assert_eq!((c.ndots, c.timeout, c.attempts), (1, Duration::from_secs(1), 2), "garbage keeps the defaults, 0 becomes 1");
}

// the real Go resolver's answers for scripted DNS replies (tests/fixtures/go_dnssrv/cases.json, scripts/gen_go_dnssrv.sh)
#[test]
fn matches_the_go_resolver() {
    let fx: serde_json::Value = serde_json::from_str(include_str!("../fixtures/go_dnssrv/cases.json")).unwrap();
    for c in fx.as_array().unwrap() {
        let recs = c["recs"].as_array().cloned().unwrap_or_default();
        let recs: Vec<_> = recs
            .iter()
            .map(|r| (r["Prio"].as_u64().unwrap() as u16, r["Weight"].as_u64().unwrap() as u16, r["Port"].as_u64().unwrap() as u16, r["Target"].as_str().unwrap().to_string()))
            .collect();
        let server = stub(recs, c["rcode"].as_u64().unwrap() as u8);
        let got = lookup_srv_with(&conf(server.clone()), "ldap", "tcp", "example.com");
        let name = c["name"].as_str().unwrap();
        match got {
            Ok((cname, addrs)) => {
                assert_eq!(c["err"].as_str().unwrap(), "", "{}", name);
                assert_eq!(cname, c["cname"].as_str().unwrap(), "{}", name);
                let mut have: Vec<_> = addrs.iter().map(|a| (a.priority, a.target.clone(), a.port, a.weight)).collect();
                have.sort();
                let mut want: Vec<_> = c["records"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|r| (r["prio"].as_u64().unwrap() as u16, r["target"].as_str().unwrap().to_string(), r["port"].as_u64().unwrap() as u16, r["weight"].as_u64().unwrap() as u16))
                    .collect();
                want.sort();
                assert_eq!(have, want, "{}", name);
            }
            Err(e) => assert_eq!(e.to_string().replace(&server, "<server>"), c["err"].as_str().unwrap(), "{}", name),
        }
    }
}

#[test]
fn weights_shuffle_inside_a_priority_but_never_across() {
    let recs: Vec<Rec> = (0..6).map(|i| (10, 5, 1000 + i, format!("h{}.example.com.", i))).chain([(5, 1, 1, "first.example.com.".into()), (20, 0, 2, "last.example.com.".into())]).collect();
    let s = stub(recs, 0);
    let mut seen_orders = std::collections::HashSet::new();
    for _ in 0..20 {
        let (_, addrs) = lookup(&conf(s.clone())).unwrap();
        assert_eq!(addrs.len(), 8);
        assert_eq!(addrs[0].target, "first.example.com.", "lower priority first");
        assert_eq!(addrs[7].target, "last.example.com.");
        let mut mid: Vec<u16> = addrs[1..7].iter().map(|a| a.port).collect();
        seen_orders.insert(mid.clone());
        mid.sort();
        assert_eq!(mid, (1000..1006).collect::<Vec<u16>>(), "a permutation of the same six records");
    }
    assert!(seen_orders.len() > 1, "equal weights are ordered randomly (20 draws of 720 orders)");
    // all weights zero: still a permutation
    let s = stub((0..4).map(|i| (1, 0, 2000 + i, format!("z{}.example.com.", i))).collect(), 0);
    let (_, addrs) = lookup(&conf(s)).unwrap();
    let mut ports: Vec<u16> = addrs.iter().map(|a| a.port).collect();
    ports.sort();
    assert_eq!(ports, vec![2000, 2001, 2002, 2003]);
}

#[test]
fn truncated_udp_answers_are_repeated_over_tcp() {
    let s = truncating_stub(vec![(1, 1, 389, "ldap1.example.com.".into())]);
    let (cname, addrs) = lookup(&conf(s)).unwrap();
    assert_eq!(cname, "_ldap._tcp.example.com.");
    assert_eq!(addrs, vec![SRV { target: "ldap1.example.com.".into(), port: 389, priority: 1, weight: 1 }]);
    // the TCP side is gone: the connection error is reported
    let udp = udp_socket_without_tcp();
    let address = udp.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let mut buffer = [0u8; 512];
        while let Ok((n, from)) = udp.recv_from(&mut buffer) {
            let mut r = answer(&buffer[..n], &[], 0);
            r[2] |= 0x02;
            let _ = udp.send_to(&r, from);
        }
    });
    let e = lookup(&conf(address.clone())).unwrap_err();
    assert_eq!(e.to_string(), format!("lookup _ldap._tcp.example.com on {}: connection refused", address));
}

#[test]
fn servers_are_tried_in_order() {
    let good = stub(vec![(1, 1, 389, "ok.example.com.".into())], 0);
    // a server that does not answer correctly, one that refuses, then a good one
    let wrong_id = udp_server(|q| {
        let mut r = answer(q, &[], 0);
        r[0] ^= 0xff;
        Some(r)
    });
    let servfail = stub(vec![], 2);
    let short = udp_server(|_| Some(vec![1, 2, 3]));
    let mut c = conf(wrong_id.clone());
    c.servers = vec![wrong_id, servfail, short, dead_udp_server(), good];
    let (_, addrs) = lookup(&c).unwrap();
    assert_eq!(addrs[0].target, "ok.example.com.");

    // NXDOMAIN is final: later servers are not asked
    let nx = stub(vec![], 3);
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let a2 = asked.clone();
    let second = udp_server(move |q| {
        a2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(answer(q, &[], 0))
    });
    let mut c = conf(nx.clone());
    c.servers = vec![nx.clone(), second];
    let e = lookup(&c).unwrap_err();
    assert_eq!(e.to_string(), format!("lookup _ldap._tcp.example.com on {}: no such host", nx));
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn failures_name_the_last_server_and_reason() {
    let wrong_id = udp_server(|q| {
        let mut r = answer(q, &[], 0);
        r[1] ^= 0xff;
        Some(r)
    });
    let e = lookup(&conf(wrong_id.clone())).unwrap_err();
    assert_eq!(e.to_string(), format!("lookup _ldap._tcp.example.com on {}: server misbehaving", wrong_id));
    let servfail = stub(vec![], 2);
    let e = lookup(&conf(servfail.clone())).unwrap_err();
    assert_eq!(e.to_string(), format!("lookup _ldap._tcp.example.com on {}: server misbehaving", servfail));
    let dead = dead_udp_server();
    let e = lookup(&conf(dead.clone())).unwrap_err();
    assert_eq!(e.to_string(), format!("lookup _ldap._tcp.example.com on {}: connection refused", dead));

    let silent = udp_server(|_| None);
    let mut c = conf(silent.clone());
    c.timeout = Duration::from_millis(150);
    let t = std::time::Instant::now();
    let e = lookup(&c).unwrap_err();
    assert_eq!(e.to_string(), format!("lookup _ldap._tcp.example.com on {}: i/o timeout", silent));
    assert!(t.elapsed() >= Duration::from_millis(140), "{:?}", t.elapsed());

    let e = lookup(&DnsConf { servers: vec![], search: vec![], ndots: 1, timeout: Duration::from_secs(1), attempts: 1 }).unwrap_err();
    assert_eq!(e.to_string(), "lookup _ldap._tcp.example.com: no such host", "no server at all");
    let mut c = conf("not-an-address".into());
    c.attempts = 1;
    let e = lookup(&c).unwrap_err();
    assert!(e.to_string().starts_with("lookup _ldap._tcp.example.com on not-an-address: "), "{}", e);
}

#[test]
fn attempts_and_search_list_drive_the_queries() {
    let (s, log) = logged_stub(vec![], 2);
    let mut c = conf(s);
    c.attempts = 3;
    c.search = vec!["corp.".into()];
    let _ = lookup_srv_with(&c, "", "", "host").unwrap_err();
    let asked = log.lock().unwrap().clone();
    // "host" has no dot (ndots 1): the search domain first, the bare name last, three attempts each
    assert_eq!(asked, vec!["host.corp."; 3].into_iter().chain(vec!["host."; 3]).map(String::from).collect::<Vec<_>>());

    // with an empty service/proto the name is looked up as it is; otherwise it gets the _service._proto prefix
    let (s, log) = logged_stub(vec![(1, 1, 389, "t.example.com.".into())], 0);
    let c = conf(s);
    assert_eq!(lookup_srv_with(&c, "", "", "plain.example.com").unwrap().0, "plain.example.com.");
    assert_eq!(lookup_srv_with(&c, "ldaps", "tcp", "example.com").unwrap().0, "_ldaps._tcp.example.com.");
    assert_eq!(log.lock().unwrap().clone(), vec!["plain.example.com.", "_ldaps._tcp.example.com."]);
}

#[test]
fn unusable_names_are_reported() {
    let s = stub(vec![], 0);
    let long_label = "x".repeat(64);
    for name in [long_label.as_str(), "a..b"] {
        let e = lookup_srv_with(&conf(s.clone()), "ldap", "tcp", name).unwrap_err();
        assert!(e.to_string().contains(&format!("on {}: invalid domain name", s)), "{:?}: {}", name, e);
    }
}

#[test]
fn replies_with_bad_names_are_rejected() {
    for target in ["has space.example.com.", "10.0.0.1.", "-lead.example.com.", "trail-.example.com.", &format!("{}.example.com.", "x".repeat(64))] {
        let s = stub(vec![(1, 1, 389, target.to_string())], 0);
        let e = lookup(&conf(s)).unwrap_err();
        assert_eq!(e.to_string(), "lookup example.com: DNS response contained records which contain invalid names", "{}", target);
    }
    // accepted: underscores, hyphens inside, digits mixed with letters, the root
    for target in ["_x-y.example.com.", "a1.example.com.", "a-b.example.com.", "."] {
        let s = stub(vec![(1, 1, 389, target.to_string())], 0);
        assert_eq!(lookup(&conf(s)).unwrap().1[0].target, target);
    }
    // an owner name that is not a domain name
    let s = udp_server(|q| {
        let mut rr = vec![];
        rr.extend(encode_name("bad name."));
        rr.extend_from_slice(&[0, 33, 0, 1, 0, 0, 0, 60]);
        let mut reader = vec![0, 1, 0, 1, 1, 133];
        reader.extend(encode_name("ok.example.com."));
        rr.extend_from_slice(&(reader.len() as u16).to_be_bytes());
        rr.extend(reader);
        Some(reply(q, 0, &[rr]))
    });
    let e = lookup(&conf(s)).unwrap_err();
    assert_eq!(e.to_string(), "lookup example.com: SRV header name is invalid");
}

#[test]
fn replies_are_parsed_defensively() {
    // every prefix of a good reply is an error or a valid answer, never a crash; cut-off ones are misbehaving servers
    let full = {
        let q = [vec![0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0], encode_name("_ldap._tcp.example.com."), vec![0, 33, 0, 1]].concat();
        reply(&q, 0, &[srv_rr(1, 2, 389, "a.example.com."), srv_rr(1, 2, 636, "b.example.com.")])
    };
    for cut in 0..full.len() {
        let part = full[..cut].to_vec();
        let s = udp_server(move |q| {
            let mut p = part.clone();
            if p.len() >= 2 {
                p[0] = q[0];
                p[1] = q[1];
            }
            Some(p)
        });
        let r = std::panic::catch_unwind(|| lookup(&conf(s)));
        assert!(r.is_ok(), "a reply cut at {} bytes must not panic", cut);
    }

    // a reply that has no SRV record in the answer section is "no such host"
    let s = udp_server(|q| {
        let cname = [vec![0xc0, 0x0c, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2], vec![0xc0, 0x0c]].concat();
        Some(reply(q, 0, &[cname]))
    });
    let e = lookup(&conf(s.clone())).unwrap_err();
    assert_eq!(e.to_string(), format!("lookup _ldap._tcp.example.com on {}: no such host", s));

    // a CNAME before the SRV records is skipped over
    let s = udp_server(|q| {
        let cname = [vec![0xc0, 0x0c, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2], vec![0xc0, 0x0c]].concat();
        Some(reply(q, 0, &[cname, srv_rr(1, 1, 389, "x.example.com.")]))
    });
    assert_eq!(lookup(&conf(s)).unwrap().1[0].port, 389);

    // an owner name made of compression pointers that point at each other
    let s = udp_server(|q| {
        let at = q.len();
        let mut r = reply(q, 0, &[]);
        r[7] = 1;
        r.extend_from_slice(&[0xc0, at as u8, 0, 33, 0, 1, 0, 0, 0, 60, 0, 0]); // the owner points at itself
        Some(r)
    });
    let e = lookup(&conf(s)).unwrap_err();
    assert!(e.to_string().ends_with("too many compression pointers"), "{}", e);
}
