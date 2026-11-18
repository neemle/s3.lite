//! `ldap::Config`: connecting (plain, ldaps, StartTLS, DNS SRV), the lookup bind, user and group lookups,
//! and every verdict of `Validate` / `ValidateOffline` / `ValidateLookup`, against the fake directory.
use crate::dnsstub;
use crate::fake::*;
use crate::testdir::{self, ALICE, BOB, GROUPS, PEOPLE, PEOPLE2, SVC_DN, SVC_PW};
use crate::tls;
use s3lite_ldap::pkg::go_ldap as g;
use s3lite_ldap::pkg::ldap::{self, dns_srv, Config, TlsConfig, Validation};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";

fn cfg(srv: &Server) -> Config {
    Config {
        enabled: true,
        server_addr: srv.addr(),
        server_insecure: true,
        lookup_bind_dn: SVC_DN.into(),
        lookup_bind_password: SVC_PW.into(),
        user_dn_search_base_dist_name: PEOPLE.into(),
        user_dn_search_filter: "(uid=%s)".into(),
        user_dn_attributes: "cn, mail".into(),
        group_search_base_dist_name: GROUPS.into(),
        group_search_filter: GROUP_FILTER.into(),
        ..Default::default()
    }
}

fn trusting() -> TlsConfig {
    TlsConfig { root_c_as: Some(Arc::new(tls::roots())), ..Default::default() }
}

fn closed_addr() -> String {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string()
}

fn code_of(e: &anyhow::Error) -> u16 {
    g::get_ldap_error(e).unwrap_or_else(|| panic!("not an LDAP error: {}", e)).result_code
}

fn expect_ok(v: &Validation) {
    assert!(v.is_ok(), "{}", v.format_error());
}

fn verdict(c: &mut Config) -> (ldap::ResultKind, String) {
    let v = c.ensure_valid();
    (v.result, v.detail)
}

// ------------------------------------------------------------------------------------------------
// Connect
// ------------------------------------------------------------------------------------------------

#[test]
fn connect_needs_an_enabled_config_and_a_known_srv_mode() {
    let mut c = Config::default();
    assert_eq!(c.open_connection().unwrap_err().to_string(), "ldap is not configured");
    c.enabled = true;
    c.srv_record_name = "bogus".into();
    assert_eq!(c.open_connection().unwrap_err().to_string(), "invalid SRV Record Name parameter");
}

#[test]
fn connect_plain_and_address_forms() {
    let srv = Server::dir(testdir::standard());
    let c = cfg(&srv);
    let mut connection = c.open_connection().expect("plain text allowed by ServerInsecure");
    c.lookup_bind(&mut connection).unwrap();
    assert_eq!(srv.binds(), vec![(SVC_DN.to_string(), SVC_PW.to_string())]);

    let mut bad = cfg(&srv);
    bad.server_addr = "[::1".into();
    assert!(bad.open_connection().unwrap_err().to_string().contains("missing ']' in address"));
    bad.server_addr = "a:b:c:1".into();
    assert!(bad.open_connection().unwrap_err().to_string().contains("too many colons in address"));
    bad.server_addr = closed_addr();
    assert_eq!(code_of(&bad.open_connection().unwrap_err()), g::LDAP_RESULT_CONNECT_ERROR);
    bad.server_addr = String::new();
    assert!(bad.open_connection().is_err(), "an empty address is no host");
}

#[test]
fn connect_reports_a_refused_dial_and_a_malformed_address() {
    let mut c = Config { enabled: true, server_start_tls: true, server_addr: closed_addr(), ..Default::default() };
    assert!(c.open_connection().is_err(), "nobody listens: the StartTLS dial fails");
    c.server_addr = "[::1".into();
    assert!(c.open_connection().is_err(), "an address that cannot be split");
}

#[test]
fn connect_without_a_port_uses_636() {
    let c = Config { enabled: true, server_addr: "127.0.0.1".into(), server_insecure: true, ..Default::default() };
    match Server::dir_on(636, testdir::standard()) {
        Some(srv) => {
            let mut connection = c.open_connection().expect("the default port is 636");
            connection.bind(SVC_DN, SVC_PW).unwrap();
            assert_eq!(srv.binds().len(), 1);
        }
        None => assert_eq!(code_of(&c.open_connection().unwrap_err()), g::LDAP_RESULT_CONNECT_ERROR, "636 cannot be served here, nobody answers"),
    }
}

#[test]
fn connect_over_ldaps() {
    let srv = Server::dir_ldaps(testdir::standard());
    let mut c = Config { enabled: true, server_addr: srv.addr(), tls: Some(trusting()), lookup_bind_dn: SVC_DN.into(), lookup_bind_password: SVC_PW.into(), ..Default::default() };
    let mut connection = c.open_connection().expect("trusted CA");
    c.lookup_bind(&mut connection).unwrap();

    // the server name of the configuration is replaced by the host that is dialed
    let mut t = trusting();
    t.server_name = "wrong.example.net".into();
    c.tls = Some(t);
    c.open_connection().expect("the SNI/verification name comes from the address");

    c.tls = None;
    let e = c.open_connection().unwrap_err();
    assert!(e.to_string().contains("TLS handshake failed"), "an empty trust store rejects the test CA: {}", e);
    c.tls = Some(TlsConfig { insecure_skip_verify: true, ..Default::default() });
    c.open_connection().expect("verification switched off");
}

#[test]
fn connect_with_start_tls() {
    let srv = Server::dir_starttls(testdir::standard());
    let mut c = Config { enabled: true, server_addr: srv.addr(), server_start_tls: true, tls: Some(trusting()), ..Default::default() };
    c.open_connection().expect("StartTLS with a trusted CA");
    // StartTLS wins over ServerInsecure
    c.server_insecure = true;
    c.open_connection().expect("still StartTLS");
    let exts = srv.requests().iter().filter(|r| matches!(&r.op, Op::Extended { oid } if oid == START_TLS_OID)).count();
    assert_eq!(exts, 2);
    c.tls = Some(TlsConfig { insecure_skip_verify: true, ..Default::default() });
    c.server_insecure = false;
    c.open_connection().expect("StartTLS without verification");
    c.tls = None;
    assert!(c.open_connection().unwrap_err().to_string().contains("TLS handshake failed"));

    // a server without StartTLS: the error comes back and the half-open connection is closed
    let plain = Server::dir(testdir::standard());
    let c = Config { enabled: true, server_addr: plain.addr(), server_start_tls: true, tls: Some(trusting()), ..Default::default() };
    let e = c.open_connection().unwrap_err();
    assert_eq!(code_of(&e), 2, "{}", e);
    std::thread::sleep(Duration::from_millis(200));
    assert!(plain.requests().iter().any(|r| matches!(r.op, Op::Unbind)), "the failed connection is closed properly");
}

#[test]
fn tls_config_converts_to_rustls() {
    assert!(TlsConfig::default().to_rustls().alpn_protocols.is_empty(), "no roots: an empty store");
    assert!(trusting().to_rustls().alpn_protocols.is_empty());
    let c = Config::default().duplicate();
    assert!(!c.enabled && c.server_addr.is_empty() && c.tls.is_none());
    let srv = Server::dir(testdir::standard());
    assert_eq!(cfg(&srv).duplicate().server_addr, srv.addr());
}

// ------------------------------------------------------------------------------------------------
// DNS SRV
// ------------------------------------------------------------------------------------------------

// The resolver of a Config is its own: the tests no longer serialize on a process-wide override.
fn with_resolver<R>(server: String, f: impl FnOnce(Option<dns_srv::DnsConf>) -> R) -> R {
    f(Some(dns_srv::DnsConf { servers: vec![server], search: vec![], ndots: 1, timeout: Duration::from_secs(2), attempts: 1 }))
}

fn srv_cfg(mode: &str, resolver: &Option<dns_srv::DnsConf>) -> Config {
    Config { enabled: true, server_addr: "example.com".into(), srv_record_name: mode.into(), server_insecure: true, lookup_bind_dn: SVC_DN.into(), lookup_bind_password: SVC_PW.into(), resolver: resolver.clone(), ..Default::default() }
}

#[test]
fn connect_through_srv_records() {
    let srv = Server::dir(testdir::standard());
    let (stub, log) = dnsstub::logged_stub(vec![(1, 1, srv.port, "localhost.".into())], 0);
    with_resolver(stub, |r| {
        let c = srv_cfg("ldap", &r);
        let mut connection = c.open_connection().expect("the SRV target is dialed on its own port");
        c.lookup_bind(&mut connection).unwrap();
        let mut c = srv_cfg("on", &r);
        c.open_connection().expect("service-less lookup of the name itself");
        c.srv_record_name = "ldaps".into();
        c.open_connection().expect("the service name only selects the DNS name, TLS comes from the configuration");
    });
    assert_eq!(log.lock().unwrap().clone(), vec!["_ldap._tcp.example.com.", "example.com.", "_ldaps._tcp.example.com."]);
    assert_eq!(srv.binds().len(), 1);
}

#[test]
fn srv_targets_work_with_tls_names() {
    let srv = Server::dir_ldaps(testdir::standard());
    let stub = dnsstub::stub(vec![(1, 1, srv.port, "localhost.".into())], 0);
    with_resolver(stub, |r| {
        let mut c = srv_cfg("ldaps", &r);
        c.server_insecure = false;
        c.tls = Some(trusting());
        let mut connection = c.open_connection().expect("the SRV target `localhost.` is dialed and verified as `localhost`");
        c.lookup_bind(&mut connection).unwrap();
    });
}

#[test]
fn srv_failover_and_failures() {
    let live = Server::dir(testdir::standard());
    let dead: u16 = closed_addr().rsplit(':').next().unwrap().parse().unwrap();
    // priority order decides: the dead server is tried first, the live one second
    let stub = dnsstub::stub(vec![(2, 1, live.port, "localhost.".into()), (1, 1, dead, "localhost.".into())], 0);
    with_resolver(stub, |r| {
        let c = srv_cfg("ldap", &r);
        let mut connection = c.open_connection().expect("falls through to the second record");
        c.lookup_bind(&mut connection).unwrap();
    });
    assert_eq!(live.binds().len(), 1);

    let dead2: u16 = closed_addr().rsplit(':').next().unwrap().parse().unwrap();
    let stub = dnsstub::stub(vec![(1, 1, dead, "localhost.".into()), (2, 1, dead2, "localhost.".into())], 0);
    let e = with_resolver(stub, |r| srv_cfg("ldap", &r).open_connection().unwrap_err());
    let text = e.to_string();
    assert!(text.starts_with("could not connect to any LDAP server: Connect err to localhost.:"), "{}", text);
    assert!(text.contains(&format!("localhost.:{} - ", dead)) && text.contains(&format!("; Connect err to localhost.:{} - ", dead2)), "{}", text);

    let stub = dnsstub::stub(vec![], 3);
    let e = with_resolver(stub.clone(), |r| srv_cfg("ldap", &r).open_connection().unwrap_err());
    assert_eq!(e.to_string(), format!("DNS SRV Record lookup error: lookup _ldap._tcp.example.com on {}: no such host", stub));
}

#[test]
fn the_system_resolver_is_used_without_a_configured_one() {
    // A name longer than a DNS name can be has no candidate to ask for: the lookup fails before any server is asked.
    let mut c = srv_cfg("ldap", &None);
    c.server_addr = format!("{}.example.com", "a".repeat(260));
    let e = c.open_connection().unwrap_err();
    assert!(e.to_string().starts_with("DNS SRV Record lookup error: lookup "), "{e}");
    assert!(e.to_string().ends_with("no such host"), "{e}");
}

// ------------------------------------------------------------------------------------------------
// lookup bind, user and group lookups
// ------------------------------------------------------------------------------------------------

#[test]
fn lookup_bind_reports_credentials_and_server_problems() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    let mut connection = c.open_connection().unwrap();
    c.lookup_bind(&mut connection).unwrap();

    c.lookup_bind_password = "wrong".into();
    let e = c.lookup_bind(&mut connection).unwrap_err();
    assert_eq!(e.to_string(), "ldap lookup bind user invalid credentials error: LDAP Result Code 49 \"Invalid Credentials\": invalid credentials");

    // no password: an unauthenticated bind, which this server refuses with 53
    let mut refusing = testdir::standard();
    refusing.unauth_bind_code = Some(53);
    let srv2 = Server::dir(refusing);
    let mut c2 = cfg(&srv2);
    c2.lookup_bind_password = String::new();
    let mut conn2 = c2.open_connection().unwrap();
    let e = c2.lookup_bind(&mut conn2).unwrap_err();
    assert_eq!(e.to_string(), "ldap client: LDAP Result Code 53 \"Unwilling To Perform\": unauthenticated bind refused");
    assert_eq!(srv2.binds(), vec![(SVC_DN.to_string(), String::new())]);

    connection.close().unwrap();
    assert!(c.lookup_bind(&mut connection).unwrap_err().to_string().starts_with("ldap client: "));
}

fn validated(srv: &Server) -> (Config, g::Conn) {
    let mut c = cfg(srv);
    expect_ok(&c.ensure_valid());
    let mut connection = c.open_connection().unwrap();
    c.lookup_bind(&mut connection).unwrap();
    (c, connection)
}

#[test]
fn lookup_username_finds_the_user_and_the_requested_attributes() {
    let srv = Server::dir(testdir::standard());
    let (c, mut connection) = validated(&srv);
    let r = c.lookup_username(&mut connection, "alice").unwrap();
    assert_eq!((r.norm_dn.as_str(), r.actual_dn.as_str()), (ALICE, ALICE));
    assert_eq!(r.attributes.get("cn"), Some(&vec!["Alice A".to_string()]));
    assert_eq!(r.attributes.get("mail"), Some(&vec!["alice@example.org".to_string()]));
    assert_eq!(r.attributes.len(), 2, "only cn and mail were asked for");
    match srv.searches().last().unwrap() {
        Op::Search { base, scope, filter, attrs, .. } => {
            assert_eq!((base.as_str(), *scope), (PEOPLE, 2));
            assert_eq!(filter, &Filter::Eq("uid".into(), "alice".into()));
            assert_eq!(attrs, &vec!["cn".to_string(), "mail".to_string()]);
        }
        other => panic!("{:?}", other),
    }
    assert_eq!(c.get_user_dn_attributes_list(), vec!["cn", "mail"]);
}

#[test]
fn lookup_dn_checks_one_entry_with_base_scope() {
    let srv = Server::dir(testdir::standard());
    let mut connection = cfg(&srv).open_connection().unwrap();
    let r = ldap::lookup_dn(&mut connection, "UID=Alice, OU=People, DC=Example, DC=Org", &["cn".to_string(), "mail".to_string()]).unwrap().expect("found");
    assert_eq!((r.norm_dn.as_str(), r.actual_dn.as_str()), (ALICE, ALICE), "the server's spelling of the DN");
    assert_eq!(r.attributes.get("cn"), Some(&vec!["Alice A".to_string()]));
    assert_eq!(r.attributes.len(), 2);
    match srv.searches().last().unwrap() {
        Op::Search { base, scope, filter, attrs, .. } => {
            assert_eq!((base.as_str(), *scope, filter.to_string()), ("UID=Alice, OU=People, DC=Example, DC=Org", 0, "(objectClass=*)".to_string()));
            assert_eq!(attrs, &vec!["cn".to_string(), "mail".to_string()]);
        }
        other => panic!("{:?}", other),
    }
    assert!(ldap::lookup_dn(&mut connection, "uid=nobody,ou=people,dc=example,dc=org", &[]).unwrap().is_none(), "no such object is no error");
    let e = ldap::lookup_dn(&mut connection, "garbage", &[]);
    assert!(e.unwrap().is_none(), "the directory does not know it either");
}

#[test]
fn lookup_dn_reports_other_failures() {
    let srv = Server::dir(testdir::standard().fail_search(ALICE, 0, 53));
    let mut connection = cfg(&srv).open_connection().unwrap();
    let e = ldap::lookup_dn(&mut connection, ALICE, &[]).unwrap_err();
    assert_eq!(e.to_string(), "ldap client: LDAP Result Code 53 \"Unwilling To Perform\": search failed");
    let two = Server::plain(|r| vec![entry(r.id, ALICE, &[]), entry(r.id, BOB, &[]), done(r.id, 0, "")]);
    let mut connection = cfg(&two).open_connection().unwrap();
    let e = ldap::lookup_dn(&mut connection, ALICE, &[]).unwrap_err();
    assert!(e.to_string().starts_with("multiple DNs found for"), "{}", e);
    let none = Server::plain(|r| vec![done(r.id, 0, "")]);
    let mut connection = cfg(&none).open_connection().unwrap();
    assert!(ldap::lookup_dn(&mut connection, ALICE, &[]).is_err(), "a base search that finds nothing is not a valid answer");
}

#[test]
fn lookup_username_without_attributes_asks_for_none() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.user_dn_attributes = String::new();
    expect_ok(&c.ensure_valid());
    let mut connection = c.open_connection().unwrap();
    let r = c.lookup_username(&mut connection, "bob").unwrap();
    assert_eq!(r.norm_dn, BOB);
    assert!(r.attributes.is_empty());
    match srv.searches().last().unwrap() {
        Op::Search { attrs, .. } => assert_eq!(attrs, &vec!["1.1".to_string()], "the no-attributes OID"),
        other => panic!("{:?}", other),
    }
}

#[test]
fn lookup_username_escapes_the_name_and_reports_misses() {
    let srv = Server::dir(testdir::standard());
    let (c, mut connection) = validated(&srv);
    let e = c.lookup_username(&mut connection, "a)(uid=*").unwrap_err();
    assert_eq!(e.to_string(), "user DN not found for: a)(uid=*");
    match srv.searches().last().unwrap() {
        Op::Search { filter, .. } => assert_eq!(filter, &Filter::Eq("uid".into(), "a)(uid=*".into()), "the injection attempt arrived as plain data"),
        other => panic!("{:?}", other),
    }
    assert_eq!(c.lookup_username(&mut connection, "nobody").unwrap_err().to_string(), "user DN not found for: nobody");
    // not validated: no base DN known, nothing to search
    let before = srv.requests().len();
    let fresh = cfg(&srv);
    assert_eq!(fresh.lookup_username(&mut connection, "alice").unwrap_err().to_string(), "user DN not found for: alice");
    assert_eq!(srv.requests().len(), before);
}

#[test]
fn lookup_username_demands_exactly_one_match() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.user_dn_search_base_dist_name = format!("{};{}", PEOPLE, PEOPLE2);
    expect_ok(&c.ensure_valid());
    assert_eq!(c.get_user_dn_search_base_dist_names().len(), 2);
    let mut connection = c.open_connection().unwrap();
    assert_eq!(c.lookup_username(&mut connection, "alice").unwrap_err().to_string(), "multiple DNs for alice found - please fix the search filter");
    assert_eq!(c.lookup_username(&mut connection, "bob").unwrap().norm_dn, BOB, "bob exists once");
}

#[test]
fn lookup_username_reports_directory_errors() {
    let srv = Server::dir(testdir::standard().fail_search(PEOPLE, 2, 32));
    let (c, mut connection) = validated(&srv);
    let e = c.lookup_username(&mut connection, "alice").unwrap_err();
    assert_eq!(e.to_string(), format!("base DN ({}) for user DN search does not exist: LDAP Result Code 32 \"No Such Object\": search failed", PEOPLE));

    let srv = Server::dir(testdir::standard().fail_search(PEOPLE, 2, 53));
    let (c, mut connection) = validated(&srv);
    let e = c.lookup_username(&mut connection, "alice").unwrap_err();
    assert_eq!(e.to_string(), "LDAP Result Code 53 \"Unwilling To Perform\": search failed");

    // an entry whose DN does not parse
    let directory = testdir::standard();
    let srv = Server::plain(move |r| match &r.op {
        Op::Search { scope: 2, .. } => vec![entry(r.id, "no equals sign", &[]), done(r.id, 0, "")],
        _ => directory.handle(r),
    });
    let (c, mut connection) = validated(&srv);
    let e = c.lookup_username(&mut connection, "alice").unwrap_err();
    assert_eq!(e.to_string(), "DN (no equals sign) parse failure: DN ended with incomplete type, value pair");
}

#[test]
fn group_memberships_by_user_dn_and_name() {
    let srv = Server::dir(testdir::standard());
    let (c, mut connection) = validated(&srv);
    let groups = c.search_for_user_groups(&mut connection, "alice", ALICE).unwrap();
    assert_eq!(groups, vec!["cn=admins,ou=groups,dc=example,dc=org", "cn=devs,ou=groups,dc=example,dc=org"]);
    match srv.searches().last().unwrap() {
        Op::Search { base, filter, attrs, .. } => {
            assert_eq!(base, GROUPS);
            assert_eq!(filter.to_string(), format!("(&(objectClass=groupOfNames)(member={}))", ALICE));
            assert_eq!(attrs, &vec!["1.1".to_string()]);
        }
        other => panic!("{:?}", other),
    }
    assert_eq!(c.search_for_user_groups(&mut connection, "bob", BOB).unwrap(), vec!["cn=devs,ou=groups,dc=example,dc=org", "cn=Ops Team,ou=groups,dc=example,dc=org"]);
    assert!(c.search_for_user_groups(&mut connection, "nobody", "uid=nobody,dc=x").unwrap().is_empty());

    // the user name may be used instead of the DN, and both can be mixed
    let mut c = cfg(&srv);
    c.group_search_filter = "(&(objectClass=groupOfNames)(memberUid=%s))".into();
    expect_ok(&c.ensure_valid());
    assert_eq!(c.search_for_user_groups(&mut connection, "alice", ALICE).unwrap().len(), 2);
    c.group_search_filter = "(|(memberUid=%s)(member=%d))".into();
    expect_ok(&c.ensure_valid());
    assert_eq!(c.search_for_user_groups(&mut connection, "bob", BOB).unwrap().len(), 2, "devs and Ops Team, each listed once by the server");
    assert_eq!(c.get_group_search_base_dist_names()[0].server_dn, GROUPS);

    // no group filter: no search at all
    let mut c = cfg(&srv);
    c.group_search_base_dist_name = String::new();
    c.group_search_filter = String::new();
    expect_ok(&c.ensure_valid());
    // the server logs requests asynchronously: let the earlier ones land before counting
    let mut before = srv.requests().len();
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let now = srv.requests().len();
        if now == before {
            break;
        }
        before = now;
    }
    assert!(c.search_for_user_groups(&mut connection, "alice", ALICE).unwrap().is_empty());
    assert_eq!(srv.requests().len(), before);
}

#[test]
fn group_lookup_errors() {
    let srv = Server::dir(testdir::standard().fail_search(GROUPS, 2, 32));
    let (c, mut connection) = validated(&srv);
    let e = c.search_for_user_groups(&mut connection, "alice", ALICE).unwrap_err();
    assert_eq!(
        e.to_string(),
        format!("error finding groups of {}: base DN ({}) for group search does not exist: LDAP Result Code 32 \"No Such Object\": search failed", ALICE, GROUPS)
    );
    let srv = Server::dir(testdir::standard().fail_search(GROUPS, 2, 53));
    let (c, mut connection) = validated(&srv);
    let e = c.search_for_user_groups(&mut connection, "alice", ALICE).unwrap_err();
    assert_eq!(e.to_string(), format!("error finding groups of {}: ldap client: LDAP Result Code 53 \"Unwilling To Perform\": search failed", ALICE));

    let directory = testdir::standard();
    let srv = Server::plain(move |r| match &r.op {
        Op::Search { base, scope: 2, .. } if base.as_str() == GROUPS => vec![entry(r.id, "=broken", &[]), done(r.id, 0, "")],
        _ => directory.handle(r),
    });
    let (c, mut connection) = validated(&srv);
    let e = c.search_for_user_groups(&mut connection, "alice", ALICE).unwrap_err();
    assert!(e.to_string().starts_with(&format!("error finding groups of {}: DN (=broken) parse failure", ALICE)), "{}", e);
}

#[test]
fn group_lookup_over_several_bases() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.group_search_base_dist_name = format!("cn=admins,{};cn=devs,{}", GROUPS, GROUPS);
    c.group_search_filter = "(&(objectClass=groupOfNames)(memberUid=%s))".into();
    expect_ok(&c.ensure_valid());
    let mut connection = c.open_connection().unwrap();
    let groups = c.search_for_user_groups(&mut connection, "alice", ALICE).unwrap();
    assert_eq!(groups, vec!["cn=admins,ou=groups,dc=example,dc=org", "cn=devs,ou=groups,dc=example,dc=org"], "one search per base, results concatenated");
}

// ------------------------------------------------------------------------------------------------
// Validate
// ------------------------------------------------------------------------------------------------

#[test]
fn validate_accepts_a_good_configuration_and_records_the_server_dns() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.user_dn_search_base_dist_name = format!(" {} ; {} ;", PEOPLE.to_uppercase(), PEOPLE2);
    let v = c.ensure_valid();
    expect_ok(&v);
    assert_eq!(v.detail, "");
    assert_eq!(v.error(), "");
    let bases = c.get_user_dn_search_base_dist_names();
    assert_eq!(bases.len(), 2);
    assert_eq!(bases[0].original, PEOPLE.to_uppercase());
    assert_eq!(bases[0].server_dn, PEOPLE, "the server's spelling is the canonical one");
    assert_eq!(bases[0].parsed.string(), PEOPLE);
    assert_eq!(bases[1].server_dn, PEOPLE2);
    assert_eq!(c.get_user_dn_attributes_list(), vec!["cn", "mail"]);
    assert_eq!(c.get_group_search_base_dist_names()[0].original, GROUPS);
    // idempotent
    expect_ok(&c.ensure_valid());
    assert_eq!(c.get_user_dn_search_base_dist_names().len(), 2);

    // every base was checked with a base-object search for its own DN
    let base_searches: Vec<(String, i64, String, Vec<String>)> = srv
        .searches()
        .into_iter()
        .filter_map(|o| match o {
            Op::Search { base, scope, filter, attrs, .. } => Some((base, scope, filter.to_string(), attrs)),
            _ => None,
        })
        .take(3)
        .collect();
    let want = |b: &str| (b.to_string(), 0, "(objectClass=*)".to_string(), vec!["1.1".to_string()]);
    assert_eq!(base_searches, vec![want(&PEOPLE.to_uppercase()), want(PEOPLE2), want(GROUPS)]);
    assert_eq!(srv.binds()[0], (SVC_DN.to_string(), SVC_PW.to_string()));
}

#[test]
fn validate_skips_what_is_not_configured() {
    let srv = Server::dir(testdir::standard());
    let mut disabled = Config { server_addr: srv.addr(), ..Default::default() };
    let v = disabled.ensure_valid();
    expect_ok(&v);
    assert_eq!(v.detail, "Config is not enabled");
    assert!(srv.requests().is_empty() && *srv.connections.lock().unwrap() == 0);

    let mut c = cfg(&srv);
    c.group_search_base_dist_name = String::new();
    c.group_search_filter = String::new();
    expect_ok(&c.ensure_valid());
    assert!(c.get_group_search_base_dist_names().is_empty());
    c.user_dn_attributes = String::new();
    expect_ok(&c.ensure_valid());
    assert!(c.get_user_dn_attributes_list().is_empty());
}

#[test]
fn validate_connection_parameters() {
    let mut c = Config { enabled: true, ..Default::default() };
    let v = c.ensure_valid();
    assert_eq!((v.result, v.detail.as_str(), v.suggestion.as_str()), (ldap::CONNECTION_PARAM_MISCONFIGURED, "Address is empty", "Set a server address."));
    c.server_addr = "x:389".into();
    c.srv_record_name = "dns".into();
    let v = c.ensure_valid();
    assert_eq!((v.result, v.detail.as_str()), (ldap::CONNECTION_PARAM_MISCONFIGURED, "SRV Record Name is invalid"));
    assert!(v.suggestion.contains("\"ldap\", \"ldaps\" or \"on\""));

    c.srv_record_name = String::new();
    c.server_insecure = true;
    c.server_addr = closed_addr();
    let v = c.ensure_valid();
    assert_eq!(v.result, ldap::CONNECTIVITY_ERROR);
    assert!(v.detail.starts_with("Could not connect to LDAP server: "), "{}", v.detail);
    assert_eq!(v.err_cause.as_deref(), Some(v.detail.trim_start_matches("Could not connect to LDAP server: ")));
    assert!(v.suggestion.contains("(4) SRV Record lookup if given"));
    let text = v.format_error();
    assert!(text.starts_with("Result: LDAP Server Connection Error\nDetail: Could not connect"), "{}", text);
    assert!(text.contains("\nSuggestion: Check:\n") && text.contains("\nDue to: "), "{}", text);
}

#[test]
fn validate_lookup_bind() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.lookup_bind_dn = String::new();
    let v = c.ensure_valid();
    assert_eq!((v.result, v.detail.as_str()), (ldap::LOOKUP_BIND_ERROR, "Lookup Bind UserDN not specified"));
    assert!(srv.binds().is_empty(), "no bind is attempted without a DN");

    let mut c = cfg(&srv);
    c.lookup_bind_password = "wrong".into();
    let v = c.ensure_valid();
    assert_eq!(v.result, ldap::LOOKUP_BIND_ERROR);
    assert_eq!(v.detail, "Error connecting as LDAP Lookup Bind user: ldap lookup bind user invalid credentials error: LDAP Result Code 49 \"Invalid Credentials\": invalid credentials");
    assert_eq!(v.err_cause.as_deref(), Some("ldap lookup bind user invalid credentials error: LDAP Result Code 49 \"Invalid Credentials\": invalid credentials"));
    assert_eq!(v.suggestion, "Check LDAP Lookup Bind user credentials and if user is allowed to login");
}

#[test]
fn validate_user_search_base() {
    let srv = Server::dir(testdir::standard());
    let cases: Vec<(&str, String)> = vec![
        ("", "UserDN search base is empty".into()),
        (" ; ;", "UserDN search base is empty".into()),
        ("ou=nonexistent,dc=example,dc=org", "UserDN search base DN failed to validate/parse: base DN `ou=nonexistent,dc=example,dc=org` not found in the LDAP server".into()),
        ("dc=example,dc=org;ou=people,dc=example,dc=org", "User Search Base DN `dc=example,dc=org` is an ancestor of `ou=people,dc=example,dc=org`".into()),
        ("ou=people,dc=example,dc=org;dc=example,dc=org", "User Search Base DN `dc=example,dc=org` is an ancestor of `ou=people,dc=example,dc=org`".into()),
    ];
    for (base, want) in cases {
        let mut c = cfg(&srv);
        c.user_dn_search_base_dist_name = base.into();
        let (kind, detail) = verdict(&mut c);
        assert_eq!((kind, detail.as_str()), (ldap::USER_SEARCH_PARAMS_MISCONFIGURED, want.as_str()), "{:?}", base);
    }
    // a failed base lookup resets the computed list
    let mut c = cfg(&srv);
    expect_ok(&c.ensure_valid());
    assert_eq!(c.get_user_dn_search_base_dist_names().len(), 1);
    c.user_dn_search_base_dist_name = "ou=nonexistent,dc=example,dc=org".into();
    assert_eq!(c.ensure_valid().result, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(c.get_user_dn_search_base_dist_names().is_empty());

    // the lookup itself fails
    let failing = Server::dir(testdir::standard().fail_search(PEOPLE, 0, 53));
    let mut c = cfg(&failing);
    let (kind, detail) = verdict(&mut c);
    assert_eq!(kind, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
    assert_eq!(detail, format!("UserDN search base DN failed to validate/parse: base DN `{}` lookup failed: ldap client: LDAP Result Code 53 \"Unwilling To Perform\": search failed", PEOPLE));

    // the server answers with an entry whose DN does not parse
    let bad = Server::plain(|r| match &r.op {
        Op::Bind { .. } => vec![bind_result(r.id, 0, "")],
        _ => vec![entry(r.id, "zzz", &[]), done(r.id, 0, "")],
    });
    let mut c = cfg(&bad);
    let (kind, detail) = verdict(&mut c);
    assert_eq!(kind, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(detail.contains("DN (zzz) parse failure"), "{}", detail);

    // a base search that returns two entries
    let two = Server::plain(|r| match &r.op {
        Op::Bind { .. } => vec![bind_result(r.id, 0, "")],
        _ => vec![entry(r.id, ALICE, &[]), entry(r.id, BOB, &[]), done(r.id, 0, "")],
    });
    let mut c = cfg(&two);
    let (_, detail) = verdict(&mut c);
    assert!(detail.contains("multiple DNs found for ou=people,dc=example,dc=org - this should not happen for a base object search"), "{}", detail);
}

#[test]
fn validate_user_attributes_and_filter() {
    let srv = Server::dir(testdir::standard());
    let t = |attributes: &str, filter: &str| {
        let mut c = cfg(&srv);
        c.user_dn_attributes = attributes.into();
        c.user_dn_search_filter = filter.into();
        verdict(&mut c)
    };
    let user = ldap::USER_SEARCH_PARAMS_MISCONFIGURED;
    assert_eq!(t("cn,1bad", "(uid=%s)"), (user, "UserDN attributes `cn,1bad` are invalid: attribute name `1bad` is invalid".into()));
    assert_eq!(t("cn, a b", "(uid=%s)").1, "UserDN attributes `cn, a b` are invalid: attribute name `a b` is invalid");
    assert_eq!(t("cn,sn-2,uid", "(uid=%s)").0, ldap::CONFIG_OK);
    assert_eq!(t("cn", ""), (user, "UserDN search filter is empty".into()));
    assert_eq!(t("cn", "(uid=%d)"), (user, "User DN search filter contains `%d`".into()));
    assert_eq!(t("cn", "(uid=x)"), (user, "User DN search filter does not contain `%s`".into()));
    assert_eq!(
        t("cn", "(uid=%s"),
        (user, "User DN search filter `(uid=%s` failed to compile: LDAP Result Code 201 \"Filter Compile Error\": ldap: unexpected end of filter".into())
    );
    assert_eq!(t("cn", "(&(uid=%s)(objectClass=*))").0, ldap::CONFIG_OK);
}

#[test]
fn validate_group_search() {
    let srv = Server::dir(testdir::standard());
    let t = |base: &str, filter: &str| {
        let mut c = cfg(&srv);
        c.group_search_base_dist_name = base.into();
        c.group_search_filter = filter.into();
        verdict(&mut c)
    };
    let grp = ldap::GROUP_SEARCH_PARAMS_MISCONFIGURED;
    assert_eq!(t(GROUPS, "").0, grp);
    assert_eq!(t(GROUPS, ""), (grp, "Group Search Filter is required.".into()));
    assert_eq!(t("", GROUP_FILTER), (grp, "Group Search Base DN is required.".into()));
    assert_eq!(t(" ; ", "(member=%d)").1, "Group Search Base DN is required.");
    assert_eq!(t("ou=missing,dc=example,dc=org", GROUP_FILTER), (grp, "Group Search Base DN failed to parse: base DN `ou=missing,dc=example,dc=org` not found in the LDAP server".into()));
    assert_eq!(
        t(&format!("{};cn=devs,{}", GROUPS, GROUPS), GROUP_FILTER),
        (grp, format!("Group Search Base DN `{}` is an ancestor of `cn=devs,{}`", GROUPS, GROUPS))
    );
    assert_eq!(t(GROUPS, "(member=x)"), (grp, "GroupSearchFilter must contain at least one of \"%s\" or \"%d\"".into()));
    assert_eq!(
        t(GROUPS, "(member=%d"),
        (grp, "Group DN search filter `(member=%d` failed to compile: LDAP Result Code 201 \"Filter Compile Error\": ldap: unexpected end of filter".into())
    );
    assert_eq!(t(GROUPS, "(memberUid=%s)").0, ldap::CONFIG_OK);
    assert_eq!(t(GROUPS, "(member=%d)").0, ldap::CONFIG_OK);
}

#[test]
fn validate_resets_the_group_list_on_failure() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    expect_ok(&c.ensure_valid());
    assert_eq!(c.get_group_search_base_dist_names().len(), 1);
    c.group_search_base_dist_name = "ou=missing,dc=example,dc=org".into();
    assert_eq!(c.ensure_valid().result, ldap::GROUP_SEARCH_PARAMS_MISCONFIGURED);
    assert!(c.get_group_search_base_dist_names().is_empty());
}

#[test]
fn validate_offline_never_connects() {
    let mut c = Config {
        enabled: true,
        server_addr: "ldap.unreachable.invalid:389".into(),
        lookup_bind_dn: SVC_DN.into(),
        user_dn_search_base_dist_name: format!("{};{}", PEOPLE, PEOPLE2),
        user_dn_search_filter: "(uid=%s)".into(),
        user_dn_attributes: "cn".into(),
        group_search_base_dist_name: GROUPS.into(),
        group_search_filter: GROUP_FILTER.into(),
        ..Default::default()
    };
    let v = c.validate_offline();
    expect_ok(&v);
    let bases = c.get_user_dn_search_base_dist_names();
    assert_eq!((bases[0].original.as_str(), bases[0].server_dn.as_str()), (PEOPLE, ""), "no server, no server DN");
    assert_eq!(bases[0].parsed.string(), PEOPLE);
    assert_eq!(c.get_user_dn_attributes_list(), vec!["cn"]);

    c.user_dn_search_base_dist_name = "not a dn".into();
    let v = c.validate_offline();
    assert_eq!(v.result, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
    assert_eq!(v.detail, "UserDN search base DN failed to validate/parse: unexpectedly failed to parse DN `not a dn`: DN ended with incomplete type, value pair");
    c.user_dn_search_base_dist_name = PEOPLE.into();
    c.group_search_base_dist_name = "=".into();
    assert_eq!(c.validate_offline().result, ldap::GROUP_SEARCH_PARAMS_MISCONFIGURED);
    c.group_search_base_dist_name = GROUPS.into();
    c.lookup_bind_dn = String::new();
    assert_eq!(c.validate_offline().result, ldap::LOOKUP_BIND_ERROR);
    c.enabled = false;
    expect_ok(&c.validate_offline());
    c.enabled = true;
    c.server_addr = String::new();
    assert_eq!(c.validate_offline().result, ldap::CONNECTION_PARAM_MISCONFIGURED);
}

// ------------------------------------------------------------------------------------------------
// ValidateLookup
// ------------------------------------------------------------------------------------------------

#[test]
fn validate_lookup_returns_dn_attributes_and_groups() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    let (res, v) = c.validate_lookup("alice");
    expect_ok(&v);
    assert_eq!((v.result, v.detail.as_str()), (ldap::CONFIG_OK, "User lookup done."));
    let r = res.expect("a result");
    assert_eq!(r.dn, ALICE);
    assert_eq!(r.dn_attributes.get("cn"), Some(&vec!["Alice A".to_string()]));
    assert_eq!(r.group_dn_memberships, vec!["cn=admins,ou=groups,dc=example,dc=org", "cn=devs,ou=groups,dc=example,dc=org"]);
    assert_eq!(*srv.connections.lock().unwrap(), 2, "one connection to validate, one to look up");

    let (res, v) = c.validate_lookup("");
    assert!(res.is_none());
    assert_eq!((v.result, v.detail.as_str(), v.suggestion.as_str()), (ldap::USER_DN_LOOKUP_ERROR, "Provided username is empty", ""));
    assert_eq!(v.error(), "User DN Lookup Error: Provided username is empty");
}

#[test]
fn validate_lookup_stops_at_an_invalid_configuration() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.user_dn_search_filter = "(uid=x)".into();
    let (res, v) = c.validate_lookup("alice");
    assert!(res.is_none());
    assert_eq!(v.result, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
}

#[test]
fn validate_lookup_failure_modes() {
    // the directory is gone after the configuration was validated
    let srv = Server::dir_limited(testdir::standard(), 1);
    let mut c = cfg(&srv);
    let (res, v) = c.validate_lookup("alice");
    assert!(res.is_none());
    assert_eq!(v.result, ldap::CONNECTIVITY_ERROR);
    assert!(v.detail.starts_with("Could not connect to LDAP server: "), "{}", v.detail);
    assert!(v.suggestion.contains("(3) LDAP server's TLS certificate is trusted") && !v.suggestion.contains("SRV"), "{}", v.suggestion);
    assert!(v.err_cause.is_some());

    // the lookup bind works for the validation and fails for the lookup
    let directory = testdir::standard();
    let binds = Arc::new(AtomicUsize::new(0));
    let b2 = binds;
    let srv = Server::plain(move |r| {
        if matches!(r.op, Op::Bind { .. }) && b2.fetch_add(1, Ordering::SeqCst) >= 1 {
            return vec![bind_result(r.id, 49, "password changed")];
        }
        directory.handle(r)
    });
    let mut c = cfg(&srv);
    let (res, v) = c.validate_lookup("alice");
    assert!(res.is_none());
    assert_eq!(v.result, ldap::LOOKUP_BIND_ERROR);
    assert!(v.detail.contains("password changed"), "{}", v.detail);

    // the user search fails, the user does not exist, the group search fails
    let cases = [
        (testdir::standard().fail_search(PEOPLE, 2, 53), "alice", ldap::USER_DN_LOOKUP_ERROR, "Got an error when looking up user (alice) DN: LDAP Result Code 53 \"Unwilling To Perform\": search failed"),
        (testdir::standard(), "nobody", ldap::USER_DN_LOOKUP_ERROR, "Got an error when looking up user (nobody) DN: user DN not found for: nobody"),
    ];
    for (directory, user, kind, detail) in cases {
        let srv = Server::dir(directory);
        let (res, v) = cfg(&srv).validate_lookup(user);
        assert!(res.is_none());
        assert_eq!((v.result, v.detail.as_str()), (kind, detail));
        assert_eq!(v.err_cause.as_deref(), Some(detail.trim_start_matches(&format!("Got an error when looking up user ({}) DN: ", user))));
    }
    let srv = Server::dir(testdir::standard().fail_search(GROUPS, 2, 53));
    let (res, v) = cfg(&srv).validate_lookup("alice");
    assert!(res.is_none());
    assert_eq!(v.result, ldap::GROUP_MEMBERSHIPS_LOOKUP_ERROR);
    assert!(v.detail.starts_with(&format!("Got an error when looking up groups for user(=>alice, dn=>{}): error finding groups of {}", ALICE, ALICE)), "{}", v.detail);
    assert!(v.suggestion.contains("group search filter or group search base DN"));
}

// ------------------------------------------------------------------------------------------------
// Validation values
// ------------------------------------------------------------------------------------------------

#[test]
fn validation_formatting() {
    let kinds = [
        (ldap::CONFIG_OK, "Config OK"),
        (ldap::CONNECTIVITY_ERROR, "LDAP Server Connection Error"),
        (ldap::CONNECTION_PARAM_MISCONFIGURED, "LDAP Server Connection Parameters Misconfigured"),
        (ldap::LOOKUP_BIND_ERROR, "LDAP Lookup Bind Error"),
        (ldap::USER_SEARCH_PARAMS_MISCONFIGURED, "User Search Parameters Misconfigured"),
        (ldap::GROUP_SEARCH_PARAMS_MISCONFIGURED, "Group Search Parameters Misconfigured"),
        (ldap::USER_DN_LOOKUP_ERROR, "User DN Lookup Error"),
        (ldap::GROUP_MEMBERSHIPS_LOOKUP_ERROR, "Group Memberships Lookup Error"),
    ];
    for (k, name) in kinds {
        assert_eq!(k.0, name);
    }
    assert_eq!(ldap::ResultKind::default().0, "");
    assert!(!Validation::default().is_ok(), "an empty kind is not ConfigOk");

    let full = Validation { result: ldap::USER_DN_LOOKUP_ERROR, detail: "d".into(), suggestion: "s".into(), err_cause: Some("c".into()) };
    assert_eq!(full.error(), "User DN Lookup Error: d");
    assert_eq!(full.to_string(), "User DN Lookup Error: d");
    assert_eq!(full.format_error(), "Result: User DN Lookup Error\nDetail: d\nSuggestion: s\nDue to: c");
    let minimal = Validation { result: ldap::USER_DN_LOOKUP_ERROR, detail: "d".into(), ..Default::default() };
    assert_eq!(minimal.format_error(), "Result: User DN Lookup Error\nDetail: d");
    let ok = Validation { result: ldap::CONFIG_OK, detail: "fine".into(), ..Default::default() };
    assert_eq!((ok.error(), ok.format_error(), ok.to_string()), (String::new(), String::new(), String::new()));
    let as_error: &dyn std::error::Error = &full;
    assert_eq!(as_error.to_string(), "User DN Lookup Error: d");
}
