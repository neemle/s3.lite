// Unit tests of the resolver internals (child module of dns_srv.rs: they reach its private items).
use super::*;

fn header(id: u16, rcode: u8, qd: u16, an: u16) -> Vec<u8> {
    let mut h = id.to_be_bytes().to_vec();
    h.extend_from_slice(&[0x81, 0x80 | rcode]);
    h.extend_from_slice(&qd.to_be_bytes());
    h.extend_from_slice(&an.to_be_bytes());
    h.extend_from_slice(&[0, 0, 0, 0]);
    h
}

// a resource record: owner name bytes, type, class IN, ttl 60, rdata
fn rr(owner: &[u8], typ: u16, rdata: &[u8]) -> Vec<u8> {
    let mut r = owner.to_vec();
    r.extend_from_slice(&typ.to_be_bytes());
    r.extend_from_slice(&[0, 1, 0, 0, 0, 60]);
    r.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    r.extend_from_slice(rdata);
    r
}

fn srvData(prio: u16, weight: u16, port: u16, target: &[u8]) -> Vec<u8> {
    let mut d = [prio, weight, port].iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
    d.extend_from_slice(target);
    d
}

// "ldap.org."
const NAME: &[u8] = &[4, b'l', b'd', b'a', b'p', 3, b'o', b'r', b'g', 0];

#[test]
fn theOverrideReplacesTheSystemConfiguration() {
    SetResolverConf(None);
    let system = resolverConf();
    assert!(!system.servers.is_empty() && system.attempts >= 1 && system.timeout >= Duration::from_secs(1));
    let custom = DnsConf { servers: vec!["127.0.0.1:5353".into()], search: vec!["x.".into()], ndots: 3, timeout: Duration::from_secs(1), attempts: 7 };
    SetResolverConf(Some(custom));
    let got = resolverConf();
    assert_eq!((got.servers, got.search, got.ndots, got.attempts), (vec!["127.0.0.1:5353".to_string()], vec!["x.".to_string()], 3, 7));
    SetResolverConf(None);
    assert_eq!(resolverConf().ndots, system.ndots, "back to the system file");
}

#[test]
fn domainNamesFollowNetIsDomainName() {
    let long_ok = "a.".repeat(126) + "a"; // 253 bytes
    let rooted = "a.".repeat(127); // 254 bytes with the root dot
    let unrooted_254 = "a.".repeat(126) + "aa";
    let valid = [".", "a", "a.b.", "A-b.c", "_srv._tcp.example.com.", "1a", "x1.y2.", "a-b-c.d"];
    for n in valid.iter().map(|s| s.to_string()).chain([long_ok, rooted, "x".repeat(63) + ".a", "a".repeat(63)]) {
        assert!(isDomainName(&n), "{:?} is a domain name", n);
    }
    let invalid = ["", "-a", "a-", "a..b", ".a", "a b", "1.2.3", "10.0.0.1.", "a.-b", "a-.b", "a.b-", "\u{e9}.example", "a!", "a_b!", "a/b"];
    for n in invalid.iter().map(|s| s.to_string()).chain([unrooted_254, "a".repeat(255), "x".repeat(64) + ".a", "x".repeat(64)]) {
        assert!(!isDomainName(&n), "{:?} is not a domain name", n);
    }
}

#[test]
fn domainBytesDependOnTheirNeighbours() {
    for (c, last, partlen, ok) in [
        (b'a', b'.', 0, true),
        (b'Z', b'x', 5, true),
        (b'_', b'.', 0, true),
        (b'9', b'-', 3, true),
        (b'-', b'a', 1, true),
        (b'-', b'.', 0, false),
        (b'.', b'a', 1, true),
        (b'.', b'.', 0, false),
        (b'.', b'-', 2, false),
        (b'.', b'a', 64, false),
        (b' ', b'a', 1, false),
        (b'/', b'a', 1, false),
    ] {
        assert_eq!(domainByteOK(c, last, partlen), ok, "{:?} after {:?}, label length {}", c as char, last as char, partlen);
    }
}

#[test]
fn namesAreReadWithCompressionPointers() {
    assert_eq!(readName(&[0], 0).unwrap(), (".".to_string(), 1), "the root");
    assert_eq!(readName(NAME, 0).unwrap(), ("ldap.org.".to_string(), 10));
    let m = [vec![3, b'f', b'o', b'o', 0], vec![3, b'b', b'a', b'r', 0xc0, 0]].concat();
    assert_eq!(readName(&m, 5).unwrap(), ("bar.foo.".to_string(), 11), "the name ends behind the first pointer");
    assert_eq!(readName(&[0xc0, 0x00], 0).unwrap_err(), "too many compression pointers");
    assert_eq!(readName(&[0xc0], 0).unwrap_err(), "short read");
    assert_eq!(readName(&[5, b'a'], 0).unwrap_err(), "short read");
    assert_eq!(readName(&[], 0).unwrap_err(), "short read");
    assert_eq!(readName(&[3, b'a', b'b', b'c'], 0).unwrap_err(), "short read", "no terminating zero");
}

#[test]
fn namesAreSkippedByTheirEncodedLength() {
    assert_eq!(skipName(&[0], 0).unwrap(), 1);
    assert_eq!(skipName(NAME, 0).unwrap(), 10);
    assert_eq!(skipName(&[1, b'a', 0xc0, 0x00, 9], 0).unwrap(), 4, "a pointer ends the name");
    assert_eq!(skipName(&[3, b'a'], 0).unwrap_err(), "short read");
    assert_eq!(skipName(&[], 0).unwrap_err(), "short read");
}

#[test]
fn headersAndSrvDataMustBeComplete() {
    let m = rr(&[0], 33, &srvData(1, 2, 3, &[0]));
    let (name, typ, rd, rdlen) = readHeader(&m, 0).unwrap();
    assert_eq!((name.as_str(), typ, rd, rdlen), (".", 33, 11, 7));
    assert_eq!(readSRV(&m, rd).unwrap(), SRV { Priority: 1, Weight: 2, Port: 3, Target: ".".into() });
    assert_eq!(readHeader(&m[..8], 0).unwrap_err(), "short read");
    assert_eq!(readHeader(&[], 0).unwrap_err(), "short read");
    assert_eq!(readSRV(&m, m.len() - 3).unwrap_err(), "short read");
    assert_eq!(readSRV(&m[..rd + 6], rd).unwrap_err(), "short read", "no target name");
}

#[test]
fn repliesAreValidatedBeforeTheyAreTrusted() {
    let question = [NAME.to_vec(), vec![0, 33, 0, 1]].concat();
    let good_srv = rr(&[0xc0, 12], 33, &srvData(5, 6, 389, NAME));

    let m = [header(7, 0, 1, 1), question.clone(), good_srv.clone()].concat();
    match parseReply(7, &m).unwrap() {
        Reply::Answers(cname, recs) => {
            assert_eq!(cname, "ldap.org.", "the owner of the first SRV record");
            assert_eq!(recs, vec![SRV { Target: "ldap.org.".into(), Port: 389, Priority: 5, Weight: 6 }]);
        }
        _ => panic!("expected answers"),
    }
    // other record types are skipped, and the question may use a pointer
    let cname = rr(&[0xc0, 12], 5, &[0]);
    let m = [header(7, 0, 1, 2), question.clone(), cname.clone(), good_srv.clone()].concat();
    assert!(matches!(parseReply(7, &m).unwrap(), Reply::Answers(_, r) if r.len() == 1));
    let ptr_question = vec![0xc0, 0x00, 0, 33, 0, 1];
    let m = [header(7, 0, 1, 1), ptr_question, good_srv.clone()].concat();
    assert!(matches!(parseReply(7, &m).unwrap(), Reply::Answers(..)));

    assert!(matches!(parseReply(7, &[header(7, 0, 1, 1), question.clone(), cname].concat()).unwrap(), Reply::NoSuchHost), "no SRV record at all");
    assert!(matches!(parseReply(7, &header(7, 3, 0, 0)).unwrap(), Reply::NoSuchHost));
    assert!(matches!(parseReply(7, &header(7, 5, 0, 0)).unwrap(), Reply::Misbehaving));
    assert!(matches!(parseReply(7, &header(7, 2, 0, 0)).unwrap(), Reply::Misbehaving));
    assert_eq!(parseReply(8, &header(7, 0, 0, 0)).err().as_deref(), Some("server misbehaving"), "another query's id");
    assert_eq!(parseReply(7, &[0; 11]).err().as_deref(), Some("server misbehaving"));
    assert_eq!(parseReply(7, &[header(7, 0, 1, 1), vec![3, b'a']].concat()).err().as_deref(), Some("short read"), "cut-off question");
    let rooted_srv = rr(&[0], 33, &srvData(5, 6, 389, NAME));
    assert_eq!(parseReply(7, &[header(7, 0, 0, 3), rooted_srv].concat()).err().as_deref(), Some("short read"), "fewer answers than announced");
    assert_eq!(parseReply(7, &[header(7, 0, 0, 1), good_srv].concat()).err().as_deref(), Some("too many compression pointers"), "an owner pointing at itself");
}

#[test]
fn queriesAreBuiltFromRootedNames() {
    let q = buildQuery(0x1234, "ldap.org.").unwrap();
    assert_eq!(&q[..2], &[0x12, 0x34]);
    assert_eq!(&q[2..12], &[1, 0, 0, 1, 0, 0, 0, 0, 0, 0], "recursion desired, one question");
    assert_eq!(&q[12..], &[NAME, &[0, 33, 0, 1]].concat()[..]);
    assert_eq!(buildQuery(1, "ldap.org").unwrap(), buildQuery(1, "ldap.org.").unwrap());
    assert_eq!(buildQuery(1, "a..org").unwrap_err(), "invalid domain name");
    assert_eq!(buildQuery(1, &format!("{}.org", "x".repeat(64))).unwrap_err(), "invalid domain name");
    assert!(buildQuery(1, &format!("{}.org", "x".repeat(63))).is_ok());
}

#[test]
fn ioErrorsGetGoStyleMessages() {
    use std::io::{Error, ErrorKind};
    assert_eq!(ioMessage(&Error::from(ErrorKind::TimedOut), "s"), "i/o timeout");
    assert_eq!(ioMessage(&Error::from(ErrorKind::WouldBlock), "s"), "i/o timeout");
    assert_eq!(ioMessage(&Error::from(ErrorKind::ConnectionRefused), "s"), "connection refused");
    assert_eq!(ioMessage(&Error::new(ErrorKind::Other, "boom"), "s"), "boom");
}

#[test]
fn serverNamesMustResolveToAnAddress() {
    let mut none = std::iter::empty::<SocketAddr>();
    assert_eq!(firstAddr(&mut none).unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
    let one = "127.0.0.1:53".parse::<SocketAddr>().unwrap();
    assert_eq!(firstAddr(&mut vec![one].into_iter()).unwrap(), one);
    assert!(udpExchange(&DnsConf::parse("", "h"), "no-port", &[0]).is_err());
    assert!(tcpExchange(&DnsConf::parse("", "h"), "no-port", &[0]).is_err());
}

#[test]
fn recordsAreOrderedByPriorityAndShuffledByWeight() {
    let mut recs: Vec<SRV> = (0..40u16).map(|i| SRV { Target: format!("h{}.", i), Port: i, Priority: (i * 7) % 5, Weight: (i * 13) % 11 }).collect();
    let mut before: Vec<u16> = recs.iter().map(|r| r.Port).collect();
    sortByPriorityWeight(&mut recs);
    assert!(recs.windows(2).all(|w| w[0].Priority <= w[1].Priority), "priorities never go down");
    let mut after: Vec<u16> = recs.iter().map(|r| r.Port).collect();
    before.sort();
    after.sort();
    assert_eq!(before, after, "nothing lost, nothing duplicated");

    // a single heavy record wins nearly always; with weight 0 everywhere the order is still a permutation
    let mut first_is_heavy = 0;
    for _ in 0..200 {
        let mut g = vec![SRV { Target: "a.".into(), Port: 1, Priority: 1, Weight: 1000 }, SRV { Target: "b.".into(), Port: 2, Priority: 1, Weight: 1 }];
        shuffleByWeight(&mut g);
        first_is_heavy += (g[0].Port == 1) as usize;
    }
    assert!(first_is_heavy > 150, "{} of 200", first_is_heavy);
    let mut z = vec![SRV { Target: "a.".into(), Port: 1, Priority: 1, Weight: 0 }; 3];
    shuffleByWeight(&mut z);
    assert_eq!(z.len(), 3);
}
