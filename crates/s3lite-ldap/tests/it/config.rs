//! `ldap::Config`: connecting (plain, ldaps, StartTLS, DNS SRV), the lookup bind, user and group lookups,
//! and every verdict of `Validate` / `ValidateOffline` / `ValidateLookup`, against the fake directory.
use crate::dnsstub;
use crate::fake::*;
use crate::testdir::{self, ALICE, BOB, GROUPS, PEOPLE, PEOPLE2, SVC_DN, SVC_PW};
use crate::tls;
use s3lite_ldap::pkg::go_ldap as g;
use s3lite_ldap::pkg::ldap::{self, dns_srv, Config, TlsConfig, Validation};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";

fn cfg(srv: &Server) -> Config {
    Config {
        Enabled: true,
        ServerAddr: srv.addr(),
        ServerInsecure: true,
        LookupBindDN: SVC_DN.into(),
        LookupBindPassword: SVC_PW.into(),
        UserDNSearchBaseDistName: PEOPLE.into(),
        UserDNSearchFilter: "(uid=%s)".into(),
        UserDNAttributes: "cn, mail".into(),
        GroupSearchBaseDistName: GROUPS.into(),
        GroupSearchFilter: GROUP_FILTER.into(),
        ..Default::default()
    }
}

fn trusting() -> TlsConfig {
    TlsConfig { RootCAs: Some(Arc::new(tls::roots())), ..Default::default() }
}

fn closed_addr() -> String {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string()
}

fn code_of(e: &anyhow::Error) -> u16 {
    g::GetLDAPError(e).unwrap_or_else(|| panic!("not an LDAP error: {}", e)).ResultCode
}

fn expect_ok(v: &Validation) {
    assert!(v.IsOk(), "{}", v.FormatError());
}

fn verdict(c: &mut Config) -> (ldap::ResultKind, String) {
    let v = c.Validate();
    (v.Result, v.Detail)
}

// ------------------------------------------------------------------------------------------------
// Connect
// ------------------------------------------------------------------------------------------------

#[test]
fn connect_needs_an_enabled_config_and_a_known_srv_mode() {
    let mut c = Config::default();
    assert_eq!(c.Connect().unwrap_err().to_string(), "ldap is not configured");
    c.Enabled = true;
    c.SRVRecordName = "bogus".into();
    assert_eq!(c.Connect().unwrap_err().to_string(), "invalid SRV Record Name parameter");
}

#[test]
fn connect_plain_and_address_forms() {
    let srv = Server::dir(testdir::standard());
    let c = cfg(&srv);
    let mut conn = c.Connect().expect("plain text allowed by ServerInsecure");
    c.LookupBind(&mut conn).unwrap();
    assert_eq!(srv.binds(), vec![(SVC_DN.to_string(), SVC_PW.to_string())]);

    let mut bad = cfg(&srv);
    bad.ServerAddr = "[::1".into();
    assert!(bad.Connect().unwrap_err().to_string().contains("missing ']' in address"));
    bad.ServerAddr = "a:b:c:1".into();
    assert!(bad.Connect().unwrap_err().to_string().contains("too many colons in address"));
    bad.ServerAddr = closed_addr();
    assert_eq!(code_of(&bad.Connect().unwrap_err()), g::LDAPResultConnectError);
    bad.ServerAddr = String::new();
    assert!(bad.Connect().is_err(), "an empty address is no host");
}

#[test]
fn connect_without_a_port_uses_636() {
    let mut c = Config { Enabled: true, ServerAddr: "127.0.0.1".into(), ServerInsecure: true, ..Default::default() };
    match Server::dir_on(636, testdir::standard()) {
        Some(srv) => {
            let mut conn = c.Connect().expect("the default port is 636");
            conn.Bind(SVC_DN, SVC_PW).unwrap();
            assert_eq!(srv.binds().len(), 1);
        }
        None => assert_eq!(code_of(&c.Connect().unwrap_err()), g::LDAPResultConnectError, "636 cannot be served here, nobody answers"),
    }
}

#[test]
fn connect_over_ldaps() {
    let srv = Server::dir_ldaps(testdir::standard());
    let mut c = Config { Enabled: true, ServerAddr: srv.addr(), TLS: Some(trusting()), LookupBindDN: SVC_DN.into(), LookupBindPassword: SVC_PW.into(), ..Default::default() };
    let mut conn = c.Connect().expect("trusted CA");
    c.LookupBind(&mut conn).unwrap();

    // the server name of the configuration is replaced by the host that is dialed
    let mut t = trusting();
    t.ServerName = "wrong.example.net".into();
    c.TLS = Some(t);
    c.Connect().expect("the SNI/verification name comes from the address");

    c.TLS = None;
    let e = c.Connect().unwrap_err();
    assert!(e.to_string().contains("TLS handshake failed"), "an empty trust store rejects the test CA: {}", e);
    c.TLS = Some(TlsConfig { InsecureSkipVerify: true, ..Default::default() });
    c.Connect().expect("verification switched off");
}

#[test]
fn connect_with_start_tls() {
    let srv = Server::dir_starttls(testdir::standard());
    let mut c = Config { Enabled: true, ServerAddr: srv.addr(), ServerStartTLS: true, TLS: Some(trusting()), ..Default::default() };
    c.Connect().expect("StartTLS with a trusted CA");
    // StartTLS wins over ServerInsecure
    c.ServerInsecure = true;
    c.Connect().expect("still StartTLS");
    let exts = srv.requests().iter().filter(|r| matches!(&r.op, Op::Extended { oid } if oid == START_TLS_OID)).count();
    assert_eq!(exts, 2);
    c.TLS = Some(TlsConfig { InsecureSkipVerify: true, ..Default::default() });
    c.ServerInsecure = false;
    c.Connect().expect("StartTLS without verification");
    c.TLS = None;
    assert!(c.Connect().unwrap_err().to_string().contains("TLS handshake failed"));

    // a server without StartTLS: the error comes back and the half-open connection is closed
    let plain = Server::dir(testdir::standard());
    let c = Config { Enabled: true, ServerAddr: plain.addr(), ServerStartTLS: true, TLS: Some(trusting()), ..Default::default() };
    let e = c.Connect().unwrap_err();
    assert_eq!(code_of(&e), 2, "{}", e);
    std::thread::sleep(Duration::from_millis(200));
    assert!(plain.requests().iter().any(|r| matches!(r.op, Op::Unbind)), "the failed connection is closed properly");
}

#[test]
fn tls_config_converts_to_rustls() {
    assert!(TlsConfig::default().ToRustls().is_ok(), "no roots: an empty store");
    assert!(trusting().ToRustls().is_ok());
    let c = Config::default().Clone();
    assert!(!c.Enabled && c.ServerAddr.is_empty() && c.TLS.is_none());
    let srv = Server::dir(testdir::standard());
    assert_eq!(cfg(&srv).Clone().ServerAddr, srv.addr());
}

// ------------------------------------------------------------------------------------------------
// DNS SRV
// ------------------------------------------------------------------------------------------------

static RESOLVER: Mutex<()> = Mutex::new(());

// The resolver override is process wide: tests that use it run one at a time.
fn with_resolver<R>(server: String, f: impl FnOnce() -> R) -> R {
    let _guard = RESOLVER.lock().unwrap_or_else(|e| e.into_inner());
    dns_srv::SetResolverConf(Some(dns_srv::DnsConf { servers: vec![server], search: vec![], ndots: 1, timeout: Duration::from_secs(2), attempts: 1 }));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    dns_srv::SetResolverConf(None);
    r.unwrap_or_else(|p| std::panic::resume_unwind(p))
}

fn srv_cfg(mode: &str) -> Config {
    Config { Enabled: true, ServerAddr: "example.com".into(), SRVRecordName: mode.into(), ServerInsecure: true, LookupBindDN: SVC_DN.into(), LookupBindPassword: SVC_PW.into(), ..Default::default() }
}

#[test]
fn connect_through_srv_records() {
    let srv = Server::dir(testdir::standard());
    let (stub, log) = dnsstub::logged_stub(vec![(1, 1, srv.port, "localhost.".into())], 0);
    with_resolver(stub, || {
        let c = srv_cfg("ldap");
        let mut conn = c.Connect().expect("the SRV target is dialed on its own port");
        c.LookupBind(&mut conn).unwrap();
        let mut c = srv_cfg("on");
        c.Connect().expect("service-less lookup of the name itself");
        c.SRVRecordName = "ldaps".into();
        c.Connect().expect("the service name only selects the DNS name, TLS comes from the configuration");
    });
    assert_eq!(log.lock().unwrap().clone(), vec!["_ldap._tcp.example.com.", "example.com.", "_ldaps._tcp.example.com."]);
    assert_eq!(srv.binds().len(), 1);
}

#[test]
fn srv_targets_work_with_tls_names() {
    let srv = Server::dir_ldaps(testdir::standard());
    let stub = dnsstub::stub(vec![(1, 1, srv.port, "localhost.".into())], 0);
    with_resolver(stub, || {
        let mut c = srv_cfg("ldaps");
        c.ServerInsecure = false;
        c.TLS = Some(trusting());
        let mut conn = c.Connect().expect("the SRV target `localhost.` is dialed and verified as `localhost`");
        c.LookupBind(&mut conn).unwrap();
    });
}

#[test]
fn srv_failover_and_failures() {
    let live = Server::dir(testdir::standard());
    let dead: u16 = closed_addr().rsplit(':').next().unwrap().parse().unwrap();
    // priority order decides: the dead server is tried first, the live one second
    let stub = dnsstub::stub(vec![(2, 1, live.port, "localhost.".into()), (1, 1, dead, "localhost.".into())], 0);
    with_resolver(stub, || {
        let c = srv_cfg("ldap");
        let mut conn = c.Connect().expect("falls through to the second record");
        c.LookupBind(&mut conn).unwrap();
    });
    assert_eq!(live.binds().len(), 1);

    let dead2: u16 = closed_addr().rsplit(':').next().unwrap().parse().unwrap();
    let stub = dnsstub::stub(vec![(1, 1, dead, "localhost.".into()), (2, 1, dead2, "localhost.".into())], 0);
    let e = with_resolver(stub, || srv_cfg("ldap").Connect().unwrap_err());
    let text = e.to_string();
    assert!(text.starts_with("could not connect to any LDAP server: Connect err to localhost.:"), "{}", text);
    assert!(text.contains(&format!("localhost.:{} - ", dead)) && text.contains(&format!("; Connect err to localhost.:{} - ", dead2)), "{}", text);

    let stub = dnsstub::stub(vec![], 3);
    let e = with_resolver(stub.clone(), || srv_cfg("ldap").Connect().unwrap_err());
    assert_eq!(e.to_string(), format!("DNS SRV Record lookup error: lookup _ldap._tcp.example.com on {}: no such host", stub));
}

// ------------------------------------------------------------------------------------------------
// lookup bind, user and group lookups
// ------------------------------------------------------------------------------------------------

#[test]
fn lookup_bind_reports_credentials_and_server_problems() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    let mut conn = c.Connect().unwrap();
    c.LookupBind(&mut conn).unwrap();

    c.LookupBindPassword = "wrong".into();
    let e = c.LookupBind(&mut conn).unwrap_err();
    assert_eq!(e.to_string(), "ldap lookup bind user invalid credentials error: LDAP Result Code 49 \"Invalid Credentials\": invalid credentials");

    // no password: an unauthenticated bind, which this server refuses with 53
    let mut refusing = testdir::standard();
    refusing.unauth_bind_code = Some(53);
    let srv2 = Server::dir(refusing);
    let mut c2 = cfg(&srv2);
    c2.LookupBindPassword = String::new();
    let mut conn2 = c2.Connect().unwrap();
    let e = c2.LookupBind(&mut conn2).unwrap_err();
    assert_eq!(e.to_string(), "ldap client: LDAP Result Code 53 \"Unwilling To Perform\": unauthenticated bind refused");
    assert_eq!(srv2.binds(), vec![(SVC_DN.to_string(), String::new())]);

    conn.Close().unwrap();
    assert!(c.LookupBind(&mut conn).unwrap_err().to_string().starts_with("ldap client: "));
}

fn validated(srv: &Server) -> (Config, g::Conn) {
    let mut c = cfg(srv);
    expect_ok(&c.Validate());
    let mut conn = c.Connect().unwrap();
    c.LookupBind(&mut conn).unwrap();
    (c, conn)
}

#[test]
fn lookup_username_finds_the_user_and_the_requested_attributes() {
    let srv = Server::dir(testdir::standard());
    let (c, mut conn) = validated(&srv);
    let r = c.LookupUsername(&mut conn, "alice").unwrap();
    assert_eq!((r.NormDN.as_str(), r.ActualDN.as_str()), (ALICE, ALICE));
    assert_eq!(r.Attributes.get("cn"), Some(&vec!["Alice A".to_string()]));
    assert_eq!(r.Attributes.get("mail"), Some(&vec!["alice@example.org".to_string()]));
    assert_eq!(r.Attributes.len(), 2, "only cn and mail were asked for");
    match srv.searches().last().unwrap() {
        Op::Search { base, scope, filter, attrs, .. } => {
            assert_eq!((base.as_str(), *scope), (PEOPLE, 2));
            assert_eq!(filter, &Filter::Eq("uid".into(), "alice".into()));
            assert_eq!(attrs, &vec!["cn".to_string(), "mail".to_string()]);
        }
        other => panic!("{:?}", other),
    }
    assert_eq!(c.GetUserDNAttributesList(), vec!["cn", "mail"]);
}

#[test]
fn lookup_dn_checks_one_entry_with_base_scope() {
    let srv = Server::dir(testdir::standard());
    let mut conn = cfg(&srv).Connect().unwrap();
    let r = ldap::LookupDN(&mut conn, "UID=Alice, OU=People, DC=Example, DC=Org", &["cn".to_string(), "mail".to_string()]).unwrap().expect("found");
    assert_eq!((r.NormDN.as_str(), r.ActualDN.as_str()), (ALICE, ALICE), "the server's spelling of the DN");
    assert_eq!(r.Attributes.get("cn"), Some(&vec!["Alice A".to_string()]));
    assert_eq!(r.Attributes.len(), 2);
    match srv.searches().last().unwrap() {
        Op::Search { base, scope, filter, attrs, .. } => {
            assert_eq!((base.as_str(), *scope, filter.to_string()), ("UID=Alice, OU=People, DC=Example, DC=Org", 0, "(objectClass=*)".to_string()));
            assert_eq!(attrs, &vec!["cn".to_string(), "mail".to_string()]);
        }
        other => panic!("{:?}", other),
    }
    assert!(ldap::LookupDN(&mut conn, "uid=nobody,ou=people,dc=example,dc=org", &[]).unwrap().is_none(), "no such object is no error");
    let e = ldap::LookupDN(&mut conn, "garbage", &[]);
    assert!(e.unwrap().is_none(), "the directory does not know it either");
}

#[test]
fn lookup_dn_reports_other_failures() {
    let srv = Server::dir(testdir::standard().fail_search(ALICE, 0, 53));
    let mut conn = cfg(&srv).Connect().unwrap();
    let e = ldap::LookupDN(&mut conn, ALICE, &[]).unwrap_err();
    assert_eq!(e.to_string(), "ldap client: LDAP Result Code 53 \"Unwilling To Perform\": search failed");
    let two = Server::plain(|r| vec![entry(r.id, ALICE, &[]), entry(r.id, BOB, &[]), done(r.id, 0, "")]);
    let mut conn = cfg(&two).Connect().unwrap();
    let e = ldap::LookupDN(&mut conn, ALICE, &[]).unwrap_err();
    assert!(e.to_string().starts_with("multiple DNs found for"), "{}", e);
    let none = Server::plain(|r| vec![done(r.id, 0, "")]);
    let mut conn = cfg(&none).Connect().unwrap();
    assert!(ldap::LookupDN(&mut conn, ALICE, &[]).is_err(), "a base search that finds nothing is not a valid answer");
}

#[test]
fn lookup_username_without_attributes_asks_for_none() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.UserDNAttributes = String::new();
    expect_ok(&c.Validate());
    let mut conn = c.Connect().unwrap();
    let r = c.LookupUsername(&mut conn, "bob").unwrap();
    assert_eq!(r.NormDN, BOB);
    assert!(r.Attributes.is_empty());
    match srv.searches().last().unwrap() {
        Op::Search { attrs, .. } => assert_eq!(attrs, &vec!["1.1".to_string()], "the no-attributes OID"),
        other => panic!("{:?}", other),
    }
}

#[test]
fn lookup_username_escapes_the_name_and_reports_misses() {
    let srv = Server::dir(testdir::standard());
    let (c, mut conn) = validated(&srv);
    let e = c.LookupUsername(&mut conn, "a)(uid=*").unwrap_err();
    assert_eq!(e.to_string(), "user DN not found for: a)(uid=*");
    match srv.searches().last().unwrap() {
        Op::Search { filter, .. } => assert_eq!(filter, &Filter::Eq("uid".into(), "a)(uid=*".into()), "the injection attempt arrived as plain data"),
        other => panic!("{:?}", other),
    }
    assert_eq!(c.LookupUsername(&mut conn, "nobody").unwrap_err().to_string(), "user DN not found for: nobody");
    // not validated: no base DN known, nothing to search
    let before = srv.requests().len();
    let fresh = cfg(&srv);
    assert_eq!(fresh.LookupUsername(&mut conn, "alice").unwrap_err().to_string(), "user DN not found for: alice");
    assert_eq!(srv.requests().len(), before);
}

#[test]
fn lookup_username_demands_exactly_one_match() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.UserDNSearchBaseDistName = format!("{};{}", PEOPLE, PEOPLE2);
    expect_ok(&c.Validate());
    assert_eq!(c.GetUserDNSearchBaseDistNames().len(), 2);
    let mut conn = c.Connect().unwrap();
    assert_eq!(c.LookupUsername(&mut conn, "alice").unwrap_err().to_string(), "multiple DNs for alice found - please fix the search filter");
    assert_eq!(c.LookupUsername(&mut conn, "bob").unwrap().NormDN, BOB, "bob exists once");
}

#[test]
fn lookup_username_reports_directory_errors() {
    let srv = Server::dir(testdir::standard().fail_search(PEOPLE, 2, 32));
    let (c, mut conn) = validated(&srv);
    let e = c.LookupUsername(&mut conn, "alice").unwrap_err();
    assert_eq!(e.to_string(), format!("base DN ({}) for user DN search does not exist: LDAP Result Code 32 \"No Such Object\": search failed", PEOPLE));

    let srv = Server::dir(testdir::standard().fail_search(PEOPLE, 2, 53));
    let (c, mut conn) = validated(&srv);
    let e = c.LookupUsername(&mut conn, "alice").unwrap_err();
    assert_eq!(e.to_string(), "LDAP Result Code 53 \"Unwilling To Perform\": search failed");

    // an entry whose DN does not parse
    let dir = testdir::standard();
    let srv = Server::plain(move |r| match &r.op {
        Op::Search { scope: 2, .. } => vec![entry(r.id, "no equals sign", &[]), done(r.id, 0, "")],
        _ => dir.handle(r),
    });
    let (c, mut conn) = validated(&srv);
    let e = c.LookupUsername(&mut conn, "alice").unwrap_err();
    assert_eq!(e.to_string(), "DN (no equals sign) parse failure: DN ended with incomplete type, value pair");
}

#[test]
fn group_memberships_by_user_dn_and_name() {
    let srv = Server::dir(testdir::standard());
    let (c, mut conn) = validated(&srv);
    let groups = c.SearchForUserGroups(&mut conn, "alice", ALICE).unwrap();
    assert_eq!(groups, vec!["cn=admins,ou=groups,dc=example,dc=org", "cn=devs,ou=groups,dc=example,dc=org"]);
    match srv.searches().last().unwrap() {
        Op::Search { base, filter, attrs, .. } => {
            assert_eq!(base, GROUPS);
            assert_eq!(filter.to_string(), format!("(&(objectClass=groupOfNames)(member={}))", ALICE));
            assert_eq!(attrs, &vec!["1.1".to_string()]);
        }
        other => panic!("{:?}", other),
    }
    assert_eq!(c.SearchForUserGroups(&mut conn, "bob", BOB).unwrap(), vec!["cn=devs,ou=groups,dc=example,dc=org", "cn=Ops Team,ou=groups,dc=example,dc=org"]);
    assert!(c.SearchForUserGroups(&mut conn, "nobody", "uid=nobody,dc=x").unwrap().is_empty());

    // the user name may be used instead of the DN, and both can be mixed
    let mut c = cfg(&srv);
    c.GroupSearchFilter = "(&(objectClass=groupOfNames)(memberUid=%s))".into();
    expect_ok(&c.Validate());
    assert_eq!(c.SearchForUserGroups(&mut conn, "alice", ALICE).unwrap().len(), 2);
    c.GroupSearchFilter = "(|(memberUid=%s)(member=%d))".into();
    expect_ok(&c.Validate());
    assert_eq!(c.SearchForUserGroups(&mut conn, "bob", BOB).unwrap().len(), 2, "devs and Ops Team, each listed once by the server");
    assert_eq!(c.GetGroupSearchBaseDistNames()[0].ServerDN, GROUPS);

    // no group filter: no search at all
    let mut c = cfg(&srv);
    c.GroupSearchBaseDistName = String::new();
    c.GroupSearchFilter = String::new();
    expect_ok(&c.Validate());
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
    assert!(c.SearchForUserGroups(&mut conn, "alice", ALICE).unwrap().is_empty());
    assert_eq!(srv.requests().len(), before);
}

#[test]
fn group_lookup_errors() {
    let srv = Server::dir(testdir::standard().fail_search(GROUPS, 2, 32));
    let (c, mut conn) = validated(&srv);
    let e = c.SearchForUserGroups(&mut conn, "alice", ALICE).unwrap_err();
    assert_eq!(
        e.to_string(),
        format!("error finding groups of {}: base DN ({}) for group search does not exist: LDAP Result Code 32 \"No Such Object\": search failed", ALICE, GROUPS)
    );
    let srv = Server::dir(testdir::standard().fail_search(GROUPS, 2, 53));
    let (c, mut conn) = validated(&srv);
    let e = c.SearchForUserGroups(&mut conn, "alice", ALICE).unwrap_err();
    assert_eq!(e.to_string(), format!("error finding groups of {}: ldap client: LDAP Result Code 53 \"Unwilling To Perform\": search failed", ALICE));

    let dir = testdir::standard();
    let srv = Server::plain(move |r| match &r.op {
        Op::Search { base, scope: 2, .. } if base.as_str() == GROUPS => vec![entry(r.id, "=broken", &[]), done(r.id, 0, "")],
        _ => dir.handle(r),
    });
    let (c, mut conn) = validated(&srv);
    let e = c.SearchForUserGroups(&mut conn, "alice", ALICE).unwrap_err();
    assert!(e.to_string().starts_with(&format!("error finding groups of {}: DN (=broken) parse failure", ALICE)), "{}", e);
}

#[test]
fn group_lookup_over_several_bases() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.GroupSearchBaseDistName = format!("cn=admins,{};cn=devs,{}", GROUPS, GROUPS);
    c.GroupSearchFilter = "(&(objectClass=groupOfNames)(memberUid=%s))".into();
    expect_ok(&c.Validate());
    let mut conn = c.Connect().unwrap();
    let groups = c.SearchForUserGroups(&mut conn, "alice", ALICE).unwrap();
    assert_eq!(groups, vec!["cn=admins,ou=groups,dc=example,dc=org", "cn=devs,ou=groups,dc=example,dc=org"], "one search per base, results concatenated");
}

// ------------------------------------------------------------------------------------------------
// Validate
// ------------------------------------------------------------------------------------------------

#[test]
fn validate_accepts_a_good_configuration_and_records_the_server_dns() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.UserDNSearchBaseDistName = format!(" {} ; {} ;", PEOPLE.to_uppercase(), PEOPLE2);
    let v = c.Validate();
    expect_ok(&v);
    assert_eq!(v.Detail, "");
    assert_eq!(v.Error(), "");
    let bases = c.GetUserDNSearchBaseDistNames();
    assert_eq!(bases.len(), 2);
    assert_eq!(bases[0].Original, PEOPLE.to_uppercase());
    assert_eq!(bases[0].ServerDN, PEOPLE, "the server's spelling is the canonical one");
    assert_eq!(bases[0].Parsed.String(), PEOPLE);
    assert_eq!(bases[1].ServerDN, PEOPLE2);
    assert_eq!(c.GetUserDNAttributesList(), vec!["cn", "mail"]);
    assert_eq!(c.GetGroupSearchBaseDistNames()[0].Original, GROUPS);
    // idempotent
    expect_ok(&c.Validate());
    assert_eq!(c.GetUserDNSearchBaseDistNames().len(), 2);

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
    let mut disabled = Config { ServerAddr: srv.addr(), ..Default::default() };
    let v = disabled.Validate();
    expect_ok(&v);
    assert_eq!(v.Detail, "Config is not enabled");
    assert!(srv.requests().is_empty() && *srv.connections.lock().unwrap() == 0);

    let mut c = cfg(&srv);
    c.GroupSearchBaseDistName = String::new();
    c.GroupSearchFilter = String::new();
    expect_ok(&c.Validate());
    assert!(c.GetGroupSearchBaseDistNames().is_empty());
    c.UserDNAttributes = String::new();
    expect_ok(&c.Validate());
    assert!(c.GetUserDNAttributesList().is_empty());
}

#[test]
fn validate_connection_parameters() {
    let mut c = Config { Enabled: true, ..Default::default() };
    let v = c.Validate();
    assert_eq!((v.Result, v.Detail.as_str(), v.Suggestion.as_str()), (ldap::ConnectionParamMisconfigured, "Address is empty", "Set a server address."));
    c.ServerAddr = "x:389".into();
    c.SRVRecordName = "dns".into();
    let v = c.Validate();
    assert_eq!((v.Result, v.Detail.as_str()), (ldap::ConnectionParamMisconfigured, "SRV Record Name is invalid"));
    assert!(v.Suggestion.contains("\"ldap\", \"ldaps\" or \"on\""));

    c.SRVRecordName = String::new();
    c.ServerInsecure = true;
    c.ServerAddr = closed_addr();
    let v = c.Validate();
    assert_eq!(v.Result, ldap::ConnectivityError);
    assert!(v.Detail.starts_with("Could not connect to LDAP server: "), "{}", v.Detail);
    assert_eq!(v.ErrCause.as_deref(), Some(v.Detail.trim_start_matches("Could not connect to LDAP server: ")));
    assert!(v.Suggestion.contains("(4) SRV Record lookup if given"));
    let text = v.FormatError();
    assert!(text.starts_with("Result: LDAP Server Connection Error\nDetail: Could not connect"), "{}", text);
    assert!(text.contains("\nSuggestion: Check:\n") && text.contains("\nDue to: "), "{}", text);
}

#[test]
fn validate_lookup_bind() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.LookupBindDN = String::new();
    let v = c.Validate();
    assert_eq!((v.Result, v.Detail.as_str()), (ldap::LookupBindError, "Lookup Bind UserDN not specified"));
    assert!(srv.binds().is_empty(), "no bind is attempted without a DN");

    let mut c = cfg(&srv);
    c.LookupBindPassword = "wrong".into();
    let v = c.Validate();
    assert_eq!(v.Result, ldap::LookupBindError);
    assert_eq!(v.Detail, "Error connecting as LDAP Lookup Bind user: ldap lookup bind user invalid credentials error: LDAP Result Code 49 \"Invalid Credentials\": invalid credentials");
    assert_eq!(v.ErrCause.as_deref(), Some("ldap lookup bind user invalid credentials error: LDAP Result Code 49 \"Invalid Credentials\": invalid credentials"));
    assert_eq!(v.Suggestion, "Check LDAP Lookup Bind user credentials and if user is allowed to login");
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
        c.UserDNSearchBaseDistName = base.into();
        let (kind, detail) = verdict(&mut c);
        assert_eq!((kind, detail.as_str()), (ldap::UserSearchParamsMisconfigured, want.as_str()), "{:?}", base);
    }
    // a failed base lookup resets the computed list
    let mut c = cfg(&srv);
    expect_ok(&c.Validate());
    assert_eq!(c.GetUserDNSearchBaseDistNames().len(), 1);
    c.UserDNSearchBaseDistName = "ou=nonexistent,dc=example,dc=org".into();
    assert_eq!(c.Validate().Result, ldap::UserSearchParamsMisconfigured);
    assert!(c.GetUserDNSearchBaseDistNames().is_empty());

    // the lookup itself fails
    let failing = Server::dir(testdir::standard().fail_search(PEOPLE, 0, 53));
    let mut c = cfg(&failing);
    let (kind, detail) = verdict(&mut c);
    assert_eq!(kind, ldap::UserSearchParamsMisconfigured);
    assert_eq!(detail, format!("UserDN search base DN failed to validate/parse: base DN `{}` lookup failed: ldap client: LDAP Result Code 53 \"Unwilling To Perform\": search failed", PEOPLE));

    // the server answers with an entry whose DN does not parse
    let bad = Server::plain(|r| match &r.op {
        Op::Bind { .. } => vec![bind_result(r.id, 0, "")],
        _ => vec![entry(r.id, "zzz", &[]), done(r.id, 0, "")],
    });
    let mut c = cfg(&bad);
    let (kind, detail) = verdict(&mut c);
    assert_eq!(kind, ldap::UserSearchParamsMisconfigured);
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
    let t = |attrs: &str, filter: &str| {
        let mut c = cfg(&srv);
        c.UserDNAttributes = attrs.into();
        c.UserDNSearchFilter = filter.into();
        verdict(&mut c)
    };
    let user = ldap::UserSearchParamsMisconfigured;
    assert_eq!(t("cn,1bad", "(uid=%s)"), (user, "UserDN attributes `cn,1bad` are invalid: attribute name `1bad` is invalid".into()));
    assert_eq!(t("cn, a b", "(uid=%s)").1, "UserDN attributes `cn, a b` are invalid: attribute name `a b` is invalid");
    assert_eq!(t("cn,sn-2,uid", "(uid=%s)").0, ldap::ConfigOk);
    assert_eq!(t("cn", ""), (user, "UserDN search filter is empty".into()));
    assert_eq!(t("cn", "(uid=%d)"), (user, "User DN search filter contains `%d`".into()));
    assert_eq!(t("cn", "(uid=x)"), (user, "User DN search filter does not contain `%s`".into()));
    assert_eq!(
        t("cn", "(uid=%s"),
        (user, "User DN search filter `(uid=%s` failed to compile: LDAP Result Code 201 \"Filter Compile Error\": ldap: unexpected end of filter".into())
    );
    assert_eq!(t("cn", "(&(uid=%s)(objectClass=*))").0, ldap::ConfigOk);
}

#[test]
fn validate_group_search() {
    let srv = Server::dir(testdir::standard());
    let t = |base: &str, filter: &str| {
        let mut c = cfg(&srv);
        c.GroupSearchBaseDistName = base.into();
        c.GroupSearchFilter = filter.into();
        verdict(&mut c)
    };
    let grp = ldap::GroupSearchParamsMisconfigured;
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
    assert_eq!(t(GROUPS, "(memberUid=%s)").0, ldap::ConfigOk);
    assert_eq!(t(GROUPS, "(member=%d)").0, ldap::ConfigOk);
}

#[test]
fn validate_resets_the_group_list_on_failure() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    expect_ok(&c.Validate());
    assert_eq!(c.GetGroupSearchBaseDistNames().len(), 1);
    c.GroupSearchBaseDistName = "ou=missing,dc=example,dc=org".into();
    assert_eq!(c.Validate().Result, ldap::GroupSearchParamsMisconfigured);
    assert!(c.GetGroupSearchBaseDistNames().is_empty());
}

#[test]
fn validate_offline_never_connects() {
    let mut c = Config {
        Enabled: true,
        ServerAddr: "ldap.unreachable.invalid:389".into(),
        LookupBindDN: SVC_DN.into(),
        UserDNSearchBaseDistName: format!("{};{}", PEOPLE, PEOPLE2),
        UserDNSearchFilter: "(uid=%s)".into(),
        UserDNAttributes: "cn".into(),
        GroupSearchBaseDistName: GROUPS.into(),
        GroupSearchFilter: GROUP_FILTER.into(),
        ..Default::default()
    };
    let v = c.ValidateOffline();
    expect_ok(&v);
    let bases = c.GetUserDNSearchBaseDistNames();
    assert_eq!((bases[0].Original.as_str(), bases[0].ServerDN.as_str()), (PEOPLE, ""), "no server, no server DN");
    assert_eq!(bases[0].Parsed.String(), PEOPLE);
    assert_eq!(c.GetUserDNAttributesList(), vec!["cn"]);

    c.UserDNSearchBaseDistName = "not a dn".into();
    let v = c.ValidateOffline();
    assert_eq!(v.Result, ldap::UserSearchParamsMisconfigured);
    assert_eq!(v.Detail, "UserDN search base DN failed to validate/parse: unexpectedly failed to parse DN `not a dn`: DN ended with incomplete type, value pair");
    c.UserDNSearchBaseDistName = PEOPLE.into();
    c.GroupSearchBaseDistName = "=".into();
    assert_eq!(c.ValidateOffline().Result, ldap::GroupSearchParamsMisconfigured);
    c.GroupSearchBaseDistName = GROUPS.into();
    c.LookupBindDN = String::new();
    assert_eq!(c.ValidateOffline().Result, ldap::LookupBindError);
    c.Enabled = false;
    expect_ok(&c.ValidateOffline());
    c.Enabled = true;
    c.ServerAddr = String::new();
    assert_eq!(c.ValidateOffline().Result, ldap::ConnectionParamMisconfigured);
}

// ------------------------------------------------------------------------------------------------
// ValidateLookup
// ------------------------------------------------------------------------------------------------

#[test]
fn validate_lookup_returns_dn_attributes_and_groups() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    let (res, v) = c.ValidateLookup("alice");
    expect_ok(&v);
    assert_eq!((v.Result, v.Detail.as_str()), (ldap::ConfigOk, "User lookup done."));
    let r = res.expect("a result");
    assert_eq!(r.DN, ALICE);
    assert_eq!(r.DNAttributes.get("cn"), Some(&vec!["Alice A".to_string()]));
    assert_eq!(r.GroupDNMemberships, vec!["cn=admins,ou=groups,dc=example,dc=org", "cn=devs,ou=groups,dc=example,dc=org"]);
    assert_eq!(*srv.connections.lock().unwrap(), 2, "one connection to validate, one to look up");

    let (res, v) = c.ValidateLookup("");
    assert!(res.is_none());
    assert_eq!((v.Result, v.Detail.as_str(), v.Suggestion.as_str()), (ldap::UserDNLookupError, "Provided username is empty", ""));
    assert_eq!(v.Error(), "User DN Lookup Error: Provided username is empty");
}

#[test]
fn validate_lookup_stops_at_an_invalid_configuration() {
    let srv = Server::dir(testdir::standard());
    let mut c = cfg(&srv);
    c.UserDNSearchFilter = "(uid=x)".into();
    let (res, v) = c.ValidateLookup("alice");
    assert!(res.is_none());
    assert_eq!(v.Result, ldap::UserSearchParamsMisconfigured);
}

#[test]
fn validate_lookup_failure_modes() {
    // the directory is gone after the configuration was validated
    let srv = Server::dir_limited(testdir::standard(), 1);
    let mut c = cfg(&srv);
    let (res, v) = c.ValidateLookup("alice");
    assert!(res.is_none());
    assert_eq!(v.Result, ldap::ConnectivityError);
    assert!(v.Detail.starts_with("Could not connect to LDAP server: "), "{}", v.Detail);
    assert!(v.Suggestion.contains("(3) LDAP server's TLS certificate is trusted") && !v.Suggestion.contains("SRV"), "{}", v.Suggestion);
    assert!(v.ErrCause.is_some());

    // the lookup bind works for the validation and fails for the lookup
    let dir = testdir::standard();
    let binds = Arc::new(AtomicUsize::new(0));
    let b2 = binds.clone();
    let srv = Server::plain(move |r| {
        if matches!(r.op, Op::Bind { .. }) && b2.fetch_add(1, Ordering::SeqCst) >= 1 {
            return vec![bind_result(r.id, 49, "password changed")];
        }
        dir.handle(r)
    });
    let mut c = cfg(&srv);
    let (res, v) = c.ValidateLookup("alice");
    assert!(res.is_none());
    assert_eq!(v.Result, ldap::LookupBindError);
    assert!(v.Detail.contains("password changed"), "{}", v.Detail);

    // the user search fails, the user does not exist, the group search fails
    let cases = [
        (testdir::standard().fail_search(PEOPLE, 2, 53), "alice", ldap::UserDNLookupError, "Got an error when looking up user (alice) DN: LDAP Result Code 53 \"Unwilling To Perform\": search failed"),
        (testdir::standard(), "nobody", ldap::UserDNLookupError, "Got an error when looking up user (nobody) DN: user DN not found for: nobody"),
    ];
    for (dir, user, kind, detail) in cases {
        let srv = Server::dir(dir);
        let (res, v) = cfg(&srv).ValidateLookup(user);
        assert!(res.is_none());
        assert_eq!((v.Result, v.Detail.as_str()), (kind, detail));
        assert_eq!(v.ErrCause.as_deref(), Some(detail.trim_start_matches(&format!("Got an error when looking up user ({}) DN: ", user))));
    }
    let srv = Server::dir(testdir::standard().fail_search(GROUPS, 2, 53));
    let (res, v) = cfg(&srv).ValidateLookup("alice");
    assert!(res.is_none());
    assert_eq!(v.Result, ldap::GroupMembershipsLookupError);
    assert!(v.Detail.starts_with(&format!("Got an error when looking up groups for user(=>alice, dn=>{}): error finding groups of {}", ALICE, ALICE)), "{}", v.Detail);
    assert!(v.Suggestion.contains("group search filter or group search base DN"));
}

// ------------------------------------------------------------------------------------------------
// Validation values
// ------------------------------------------------------------------------------------------------

#[test]
fn validation_formatting() {
    let kinds = [
        (ldap::ConfigOk, "Config OK"),
        (ldap::ConnectivityError, "LDAP Server Connection Error"),
        (ldap::ConnectionParamMisconfigured, "LDAP Server Connection Parameters Misconfigured"),
        (ldap::LookupBindError, "LDAP Lookup Bind Error"),
        (ldap::UserSearchParamsMisconfigured, "User Search Parameters Misconfigured"),
        (ldap::GroupSearchParamsMisconfigured, "Group Search Parameters Misconfigured"),
        (ldap::UserDNLookupError, "User DN Lookup Error"),
        (ldap::GroupMembershipsLookupError, "Group Memberships Lookup Error"),
    ];
    for (k, name) in kinds {
        assert_eq!(k.0, name);
    }
    assert_eq!(ldap::ResultKind::default().0, "");
    assert!(!Validation::default().IsOk(), "an empty kind is not ConfigOk");

    let full = Validation { Result: ldap::UserDNLookupError, Detail: "d".into(), Suggestion: "s".into(), ErrCause: Some("c".into()) };
    assert_eq!(full.Error(), "User DN Lookup Error: d");
    assert_eq!(full.to_string(), "User DN Lookup Error: d");
    assert_eq!(full.FormatError(), "Result: User DN Lookup Error\nDetail: d\nSuggestion: s\nDue to: c");
    let minimal = Validation { Result: ldap::UserDNLookupError, Detail: "d".into(), ..Default::default() };
    assert_eq!(minimal.FormatError(), "Result: User DN Lookup Error\nDetail: d");
    let ok = Validation { Result: ldap::ConfigOk, Detail: "fine".into(), ..Default::default() };
    assert_eq!((ok.Error(), ok.FormatError(), ok.to_string()), (String::new(), String::new(), String::new()));
    let as_error: &dyn std::error::Error = &full;
    assert_eq!(as_error.to_string(), "User DN Lookup Error: d");
}
