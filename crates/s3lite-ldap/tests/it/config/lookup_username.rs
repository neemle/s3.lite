use crate::fake::*;
use crate::{dnsstub, testdir, tls};
use crate::testdir::{ALICE, BOB, GROUPS, PEOPLE, PEOPLE2, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::{go_ldap, ldap};
use s3lite_ldap::pkg::ldap::{Config, TlsConfig, Validation, dns_srv};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::config::connect_srv::{cfg, expect_ok};

// ------------------------------------------------------------------------------------------------
// lookup bind, user and group lookups
// ------------------------------------------------------------------------------------------------

#[test]
fn lookup_bind_reports_credentials_and_server_problems() {
    let srv = Server::dir(testdir::standard());
    let mut config = cfg(&srv);
    let mut connection = config.open_connection().unwrap();
    config.lookup_bind(&mut connection).unwrap();

    config.lookup_bind_password = "wrong".into();
    let error = config.lookup_bind(&mut connection).unwrap_err();
    assert_eq!(error.to_string(), "ldap lookup bind user invalid credentials error: LDAP Result Code 49 \"Invalid Credentials\": invalid credentials");

    // no password: an unauthenticated bind, which this server refuses with 53
    let mut refusing = testdir::standard();
    refusing.unauth_bind_code = Some(53);
    let srv2 = Server::dir(refusing);
    let mut c2 = cfg(&srv2);
    c2.lookup_bind_password = String::new();
    let mut conn2 = c2.open_connection().unwrap();
    let error = c2.lookup_bind(&mut conn2).unwrap_err();
    assert_eq!(error.to_string(), "ldap client: LDAP Result Code 53 \"Unwilling To Perform\": unauthenticated bind refused");
    assert_eq!(srv2.binds(), vec![(SVC_DN.to_string(), String::new())]);

    connection.close().unwrap();
    assert!(config.lookup_bind(&mut connection).unwrap_err().to_string().starts_with("ldap client: "));
}

fn validated(srv: &Server) -> (Config, go_ldap::Conn) {
    let mut config = cfg(srv);
    expect_ok(&config.ensure_valid());
    let mut connection = config.open_connection().unwrap();
    config.lookup_bind(&mut connection).unwrap();
    (config, connection)
}

#[test]
fn lookup_username_finds_the_user_and_the_requested_attributes() {
    let srv = Server::dir(testdir::standard());
    let (config, mut connection) = validated(&srv);
    let username = config.lookup_username(&mut connection, "alice").unwrap();
    assert_eq!((username.norm_dn.as_str(), username.actual_dn.as_str()), (ALICE, ALICE));
    assert_eq!(username.attributes.get("cn"), Some(&vec!["Alice A".to_string()]));
    assert_eq!(username.attributes.get("mail"), Some(&vec!["alice@example.org".to_string()]));
    assert_eq!(username.attributes.len(), 2, "only cn and mail were asked for");
    match srv.searches().last().unwrap() {
        Op::Search { base, scope, filter, attrs, .. } => {
            assert_eq!((base.as_str(), *scope), (PEOPLE, 2));
            assert_eq!(filter, &Filter::Eq("uid".into(), "alice".into()));
            assert_eq!(attrs, &vec!["cn".to_string(), "mail".to_string()]);
        }
        other => panic!("{:?}", other),
    }
    assert_eq!(config.get_user_dn_attributes_list(), vec!["cn", "mail"]);
}

#[test]
fn lookup_dn_checks_one_entry_with_base_scope() {
    let srv = Server::dir(testdir::standard());
    let mut connection = cfg(&srv).open_connection().unwrap();
    let test_lookup_dn = ldap::lookup_dn(&mut connection, "UID=Alice, OU=People, DC=Example, DC=Org", &["cn".to_string(), "mail".to_string()]).unwrap().expect("found");
    assert_eq!((test_lookup_dn.norm_dn.as_str(), test_lookup_dn.actual_dn.as_str()), (ALICE, ALICE), "the server's spelling of the DN");
    assert_eq!(test_lookup_dn.attributes.get("cn"), Some(&vec!["Alice A".to_string()]));
    assert_eq!(test_lookup_dn.attributes.len(), 2);
    match srv.searches().last().unwrap() {
        Op::Search { base, scope, filter, attrs, .. } => {
            assert_eq!((base.as_str(), *scope, filter.to_string()), ("UID=Alice, OU=People, DC=Example, DC=Org", 0, "(objectClass=*)".to_string()));
            assert_eq!(attrs, &vec!["cn".to_string(), "mail".to_string()]);
        }
        other => panic!("{:?}", other),
    }
    assert!(ldap::lookup_dn(&mut connection, "uid=nobody,ou=people,dc=example,dc=org", &[]).unwrap().is_none(), "no such object is no error");
    let other_lookup_dn = ldap::lookup_dn(&mut connection, "garbage", &[]);
    assert!(other_lookup_dn.unwrap().is_none(), "the directory does not know it either");
}

#[test]
fn lookup_dn_reports_other_failures() {
    let srv = Server::dir(testdir::standard().fail_search(ALICE, 0, 53));
    let mut connection = cfg(&srv).open_connection().unwrap();
    let error = ldap::lookup_dn(&mut connection, ALICE, &[]).unwrap_err();
    assert_eq!(error.to_string(), "ldap client: LDAP Result Code 53 \"Unwilling To Perform\": search failed");
    let two = Server::plain(|item| vec![entry(item.id, ALICE, &[]), entry(item.id, BOB, &[]), done(item.id, 0, "")]);
    let mut connection = cfg(&two).open_connection().unwrap();
    let error = ldap::lookup_dn(&mut connection, ALICE, &[]).unwrap_err();
    assert!(error.to_string().starts_with("multiple DNs found for"), "{}", error);
    let none = Server::plain(|item| vec![done(item.id, 0, "")]);
    let mut connection = cfg(&none).open_connection().unwrap();
    assert!(ldap::lookup_dn(&mut connection, ALICE, &[]).is_err(), "a base search that finds nothing is not a valid answer");
}

#[test]
fn lookup_username_without_attributes_asks_for_none() {
    let srv = Server::dir(testdir::standard());
    let mut config = cfg(&srv);
    config.user_dn_attributes = String::new();
    expect_ok(&config.ensure_valid());
    let mut connection = config.open_connection().unwrap();
    let username = config.lookup_username(&mut connection, "bob").unwrap();
    assert_eq!(username.norm_dn, BOB);
    assert!(username.attributes.is_empty());
    match srv.searches().last().unwrap() {
        Op::Search { attrs, .. } => assert_eq!(attrs, &vec!["1.1".to_string()], "the no-attributes OID"),
        other => panic!("{:?}", other),
    }
}

#[test]
fn lookup_username_escapes_the_name_and_reports_misses() {
    let srv = Server::dir(testdir::standard());
    let (config, mut connection) = validated(&srv);
    let error = config.lookup_username(&mut connection, "a)(uid=*").unwrap_err();
    assert_eq!(error.to_string(), "user DN not found for: a)(uid=*");
    match srv.searches().last().unwrap() {
        Op::Search { filter, .. } => assert_eq!(filter, &Filter::Eq("uid".into(), "a)(uid=*".into()), "the injection attempt arrived as plain data"),
        other => panic!("{:?}", other),
    }
    assert_eq!(config.lookup_username(&mut connection, "nobody").unwrap_err().to_string(), "user DN not found for: nobody");
    // not validated: no base DN known, nothing to search
    let before = srv.requests().len();
    let fresh = cfg(&srv);
    assert_eq!(fresh.lookup_username(&mut connection, "alice").unwrap_err().to_string(), "user DN not found for: alice");
    assert_eq!(srv.requests().len(), before);
}

#[test]
fn lookup_username_demands_exactly_one_match() {
    let srv = Server::dir(testdir::standard());
    let mut config = cfg(&srv);
    config.user_dn_search_base_dist_name = format!("{};{}", PEOPLE, PEOPLE2);
    expect_ok(&config.ensure_valid());
    assert_eq!(config.get_user_dn_search_base_dist_names().len(), 2);
    let mut connection = config.open_connection().unwrap();
    assert_eq!(config.lookup_username(&mut connection, "alice").unwrap_err().to_string(), "multiple DNs for alice found - please fix the search filter");
    assert_eq!(config.lookup_username(&mut connection, "bob").unwrap().norm_dn, BOB, "bob exists once");
}

#[test]
fn lookup_username_reports_directory_errors() {
    let srv = Server::dir(testdir::standard().fail_search(PEOPLE, 2, 32));
    let (config, mut connection) = validated(&srv);
    let error = config.lookup_username(&mut connection, "alice").unwrap_err();
    assert_eq!(error.to_string(), format!("base DN ({}) for user DN search does not exist: LDAP Result Code 32 \"No Such Object\": search failed", PEOPLE));

    let srv = Server::dir(testdir::standard().fail_search(PEOPLE, 2, 53));
    let (config, mut connection) = validated(&srv);
    let error = config.lookup_username(&mut connection, "alice").unwrap_err();
    assert_eq!(error.to_string(), "LDAP Result Code 53 \"Unwilling To Perform\": search failed");

    // an entry whose DN does not parse
    let directory = testdir::standard();
    let srv = Server::plain(move |item| match &item.op {
        Op::Search { scope: 2, .. } => vec![entry(item.id, "no equals sign", &[]), done(item.id, 0, "")],
        _ => directory.handle(item),
    });
    let (config, mut connection) = validated(&srv);
    let error = config.lookup_username(&mut connection, "alice").unwrap_err();
    assert_eq!(error.to_string(), "DN (no equals sign) parse failure: DN ended with incomplete type, value pair");
}

#[test]
fn group_memberships_by_user_dn_and_name() {
    let srv = Server::dir(testdir::standard());
    let (config, mut connection) = validated(&srv);
    let groups = config.search_for_user_groups(&mut connection, "alice", ALICE).unwrap();
    assert_eq!(groups, vec!["cn=admins,ou=groups,dc=example,dc=org", "cn=devs,ou=groups,dc=example,dc=org"]);
    match srv.searches().last().unwrap() {
        Op::Search { base, filter, attrs, .. } => {
            assert_eq!(base, GROUPS);
            assert_eq!(filter.to_string(), format!("(&(objectClass=groupOfNames)(member={}))", ALICE));
            assert_eq!(attrs, &vec!["1.1".to_string()]);
        }
        other => panic!("{:?}", other),
    }
    assert_eq!(config.search_for_user_groups(&mut connection, "bob", BOB).unwrap(), vec!["cn=devs,ou=groups,dc=example,dc=org", "cn=Ops Team,ou=groups,dc=example,dc=org"]);
    assert!(config.search_for_user_groups(&mut connection, "nobody", "uid=nobody,dc=x").unwrap().is_empty());

    // the user name may be used instead of the DN, and both can be mixed
    let mut config = cfg(&srv);
    config.group_search_filter = "(&(objectClass=groupOfNames)(memberUid=%s))".into();
    expect_ok(&config.ensure_valid());
    assert_eq!(config.search_for_user_groups(&mut connection, "alice", ALICE).unwrap().len(), 2);
    config.group_search_filter = "(|(memberUid=%s)(member=%d))".into();
    expect_ok(&config.ensure_valid());
    assert_eq!(config.search_for_user_groups(&mut connection, "bob", BOB).unwrap().len(), 2, "devs and Ops Team, each listed once by the server");
    assert_eq!(config.get_group_search_base_dist_names()[0].server_dn, GROUPS);

    // no group filter: no search at all
    let mut config = cfg(&srv);
    config.group_search_base_dist_name = String::new();
    config.group_search_filter = String::new();
    expect_ok(&config.ensure_valid());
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
    assert!(config.search_for_user_groups(&mut connection, "alice", ALICE).unwrap().is_empty());
    assert_eq!(srv.requests().len(), before);
}

#[test]
fn group_lookup_errors() {
    let srv = Server::dir(testdir::standard().fail_search(GROUPS, 2, 32));
    let (config, mut connection) = validated(&srv);
    let error = config.search_for_user_groups(&mut connection, "alice", ALICE).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("error finding groups of {}: base DN ({}) for group search does not exist: LDAP Result Code 32 \"No Such Object\": search failed", ALICE, GROUPS)
    );
    let srv = Server::dir(testdir::standard().fail_search(GROUPS, 2, 53));
    let (config, mut connection) = validated(&srv);
    let error = config.search_for_user_groups(&mut connection, "alice", ALICE).unwrap_err();
    assert_eq!(error.to_string(), format!("error finding groups of {}: ldap client: LDAP Result Code 53 \"Unwilling To Perform\": search failed", ALICE));

    let directory = testdir::standard();
    let srv = Server::plain(move |item| match &item.op {
        Op::Search { base, scope: 2, .. } if base.as_str() == GROUPS => vec![entry(item.id, "=broken", &[]), done(item.id, 0, "")],
        _ => directory.handle(item),
    });
    let (config, mut connection) = validated(&srv);
    let error = config.search_for_user_groups(&mut connection, "alice", ALICE).unwrap_err();
    assert!(error.to_string().starts_with(&format!("error finding groups of {}: DN (=broken) parse failure", ALICE)), "{}", error);
}

#[test]
fn group_lookup_over_several_bases() {
    let srv = Server::dir(testdir::standard());
    let mut config = cfg(&srv);
    config.group_search_base_dist_name = format!("cn=admins,{};cn=devs,{}", GROUPS, GROUPS);
    config.group_search_filter = "(&(objectClass=groupOfNames)(memberUid=%s))".into();
    expect_ok(&config.ensure_valid());
    let mut connection = config.open_connection().unwrap();
    let groups = config.search_for_user_groups(&mut connection, "alice", ALICE).unwrap();
    assert_eq!(groups, vec!["cn=admins,ou=groups,dc=example,dc=org", "cn=devs,ou=groups,dc=example,dc=org"], "one search per base, results concatenated");
}
