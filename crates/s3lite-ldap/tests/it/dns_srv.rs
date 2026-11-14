//! LDAP `srv_record_name`: the DNS SRV client behind `Config::Connect` (DOS-83) against the real Go resolver.
//! tests/fixtures/go_dnssrv/cases.json is produced by scripts/gen_go_dnssrv.sh (tests/fixtures/go_dnssrv/gen/main.go): the
//! answers and error texts of Go's `net.Resolver.LookupSRV` for scripted DNS replies; a UDP stub replays the same replies here.
use s3lite::pkg::ldap::dns_srv::{DnsConf, LookupSRVWith};
use std::net::UdpSocket;
use std::time::Duration;


// a one-shot UDP stub answering every question with the given SRV records
fn stub(records: Vec<(u16, u16, u16, String)>, rcode: u8) -> String {
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = sock.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        while let Ok((n, from)) = sock.recv_from(&mut buf) {
            let q = &buf[..n];
            let mut r = q.to_vec();
            r[2] = 0x81;
            r[3] = 0x80 | rcode;
            r[6] = 0;
            r[7] = records.len() as u8;
            if rcode == 0 {
                for (p, w, port, target) in &records {
                    r.extend_from_slice(&[0xc0, 0x0c, 0, 33, 0, 1, 0, 0, 0, 60]);
                    let mut rd = Vec::new();
                    for v in [p, w, port] {
                        rd.extend_from_slice(&v.to_be_bytes());
                    }
                    for l in target.trim_end_matches('.').split('.') {
                        rd.push(l.len() as u8);
                        rd.extend_from_slice(l.as_bytes());
                    }
                    rd.push(0);
                    r.extend_from_slice(&(rd.len() as u16).to_be_bytes());
                    r.extend_from_slice(&rd);
                }
            }
            let _ = sock.send_to(&r, from);
        }
    });
    addr
}

fn conf(server: String) -> DnsConf {
    DnsConf { servers: vec![server], search: Vec::new(), ndots: 1, timeout: Duration::from_secs(2), attempts: 1 }
}

#[test]
fn srv_records_are_ordered_by_priority() {
    let s = stub(vec![(20, 1, 389, "b.example.com.".into()), (10, 1, 636, "a.example.com.".into()), (30, 5, 389, "c.example.com.".into())], 0);
    let (cname, addrs) = LookupSRVWith(&conf(s), "ldaps", "tcp", "example.com").unwrap();
    assert_eq!(cname, "_ldaps._tcp.example.com.");
    let t: Vec<_> = addrs.iter().map(|a| (a.Priority, a.Target.as_str(), a.Port)).collect();
    assert_eq!(t, vec![(10, "a.example.com.", 636), (20, "b.example.com.", 389), (30, "c.example.com.", 389)]);
}

#[test]
fn nxdomain_is_no_such_host() {
    let s = stub(Vec::new(), 3);
    let e = LookupSRVWith(&conf(s.clone()), "ldap", "tcp", "nx.example.com").unwrap_err();
    assert_eq!(e.to_string(), format!("lookup _ldap._tcp.nx.example.com on {}: no such host", s));
}

#[test]
fn name_list_follows_ndots_and_search() {
    let c = DnsConf { servers: vec![], search: vec!["corp.".into(), "lan.".into()], ndots: 1, timeout: Duration::from_secs(1), attempts: 1 };
    assert_eq!(c.nameList("a.b"), vec!["a.b.", "a.b.corp.", "a.b.lan."]);
    assert_eq!(c.nameList("a"), vec!["a.corp.", "a.lan.", "a."]);
    assert_eq!(c.nameList("a.b."), vec!["a.b."]);
}

#[test]
fn resolv_conf_parsing() {
    let c = DnsConf::parse("nameserver 10.0.0.1\nnameserver ::1\nsearch a.com b.com\noptions ndots:2 timeout:3 attempts:4\n", "h");
    assert_eq!(c.servers, vec!["10.0.0.1:53", "[::1]:53"]);
    assert_eq!((c.ndots, c.attempts, c.timeout), (2, 4, Duration::from_secs(3)));
    assert_eq!(c.search, vec!["a.com.", "b.com."]);
}

// the real Go resolver's answers for scripted DNS replies (tests/fixtures/go_dnssrv/cases.json, scripts/gen_go_dnssrv.sh)
#[test]
fn matches_the_go_resolver() {
    let fx: serde_json::Value = serde_json::from_str(include_str!("fixtures/go_dnssrv/cases.json")).unwrap();
    for c in fx.as_array().unwrap() {
        let recs = c["recs"].as_array().cloned().unwrap_or_default();
        let recs: Vec<_> = recs
            .iter()
            .map(|r| (r["Prio"].as_u64().unwrap() as u16, r["Weight"].as_u64().unwrap() as u16, r["Port"].as_u64().unwrap() as u16, r["Target"].as_str().unwrap().to_string()))
            .collect();
        let server = stub(recs, c["rcode"].as_u64().unwrap() as u8);
        let got = LookupSRVWith(&conf(server.clone()), "ldap", "tcp", "example.com");
        let name = c["name"].as_str().unwrap();
        match got {
            Ok((cname, addrs)) => {
                assert_eq!(c["err"].as_str().unwrap(), "", "{}", name);
                assert_eq!(cname, c["cname"].as_str().unwrap(), "{}", name);
                let mut have: Vec<_> = addrs.iter().map(|a| (a.Priority, a.Target.clone(), a.Port, a.Weight)).collect();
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

