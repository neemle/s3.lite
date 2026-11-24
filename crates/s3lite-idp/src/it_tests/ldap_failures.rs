//! LDAP identity operations when the directory misbehaves in the middle of an operation, and the configuration
//! values that cannot be used.
use crate::it_tests::fake::{bind_result, done, norm_dn, Op, Server};
use crate::it_tests::ldap::{lines, lookup};
use crate::it_tests::common::{cfg, clean, env_with};
use crate::it_tests::testdir::{self, ALICE, GROUPS, PEOPLE, SVC_DN};
use s3lite_config::internal::config;
use crate::internal::config::identity::ldap::{self, is_auth_error};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The standard directory behind a server that, once armed, refuses the searches of the listed (base, scope) pairs
/// with result code 50 and, when `refuse_rebind` is set, every bind of the service account after the user alice has
/// bound successfully.
struct Flaky {
    server: Server,
    armed: Arc<AtomicBool>,
}

fn flaky(refused: &[(&str, i64)], refuse_rebind: bool) -> Flaky {
    let refused: Vec<(String, i64)> = refused.iter().map(|(base, scope)| (norm_dn(base), *scope)).collect();
    let armed = Arc::new(AtomicBool::new(false));
    let (flag, user_bound) = (armed.clone(), Arc::new(AtomicBool::new(false)));
    let directory = testdir::standard();
    let server = Server::plain(move |request| match &request.op {
        Op::Search { base, scope, .. } if flag.load(Ordering::SeqCst) && refused.iter().any(|(refused_base, refused_scope)| *refused_base == norm_dn(base) && refused_scope == scope) => {
            vec![done(request.id, 50, "insufficient access")]
        }
        Op::Bind { dn, pw } if refuse_rebind && flag.load(Ordering::SeqCst) && norm_dn(dn) == norm_dn(SVC_DN) && user_bound.load(Ordering::SeqCst) && !pw.is_empty() => {
            vec![bind_result(request.id, 49, "invalid credentials")]
        }
        Op::Bind { dn, pw } if norm_dn(dn) == norm_dn(ALICE) && pw == "alicepw" => {
            user_bound.store(true, Ordering::SeqCst);
            directory.handle(request)
        }
        _ => directory.handle(request),
    });
    Flaky { server, armed }
}

impl Flaky {
    /// The configuration (validated while the server still behaves), then the failures are switched on.
    fn config(&self) -> ldap::Config {
        let configuration = lookup(&self.server);
        self.armed.store(true, Ordering::SeqCst);
        configuration
    }
}

/// Every operation that opens its own connection, as (name, did it fail).
fn failures(config: &ldap::Config) -> Vec<(&'static str, bool)> {
    let names = HashMap::from([(ALICE.to_string(), "alice".to_string())]);
    vec![
        ("lookup_user_dn", config.lookup_user_dn("alice").is_err()),
        ("get_validated_dn_for_username", config.get_validated_dn_for_username("alice").is_err()),
        ("get_validated_dn_for_username (DN)", config.get_validated_dn_for_username(ALICE).is_err()),
        ("get_validated_dn_with_groups", config.get_validated_dn_with_groups("alice").is_err()),
        ("get_validated_group_dn", config.get_validated_group_dn(None, &format!("cn=admins,{GROUPS}")).is_err()),
        ("bind", config.bind("alice", "alicepw").is_err()),
        ("get_non_eligible_user_dist_names", config.get_non_eligible_user_dist_names(&[ALICE.to_string()]).is_err()),
        ("lookup_group_memberships", config.lookup_group_memberships(&[ALICE.to_string()], &names).is_err()),
    ]
}

#[test]
fn every_operation_reports_an_unreachable_directory_or_a_refused_service_account() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let mut dead = lookup(&srv);
    dead.ldap.server_addr = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    for (name, failed) in failures(&dead) {
        assert!(failed, "{name} must fail without a directory");
    }
    let mut refused = lookup(&srv);
    refused.ldap.lookup_bind_password = "not the password".into();
    for (name, failed) in failures(&refused) {
        assert!(failed, "{name} must fail when the service account is refused");
    }
}

#[test]
fn a_refused_user_search_fails_the_operations_that_look_users_up_by_name() {
    let _e = clean();
    let directory = flaky(&[(PEOPLE, 2)], false);
    let config = directory.config();
    for call in [
        config.lookup_user_dn("alice").map(|_| ()),
        config.get_validated_dn_for_username("alice").map(|_| ()),
        config.get_validated_dn_with_groups("alice").map(|_| ()),
        config.bind("alice", "alicepw").map(|_| ()),
    ] {
        let error = call.unwrap_err();
        assert!(error.to_string().contains("Unable to find user DN"), "{error}");
        assert!(!is_auth_error(&error), "a directory error is not an authentication failure: {error}");
    }
}

#[test]
fn a_refused_dn_lookup_fails_the_validation_of_a_dn() {
    let _e = clean();
    let admins = format!("cn=admins,{GROUPS}");
    let directory = flaky(&[(ALICE, 0), (&admins, 0)], false);
    let config = directory.config();
    assert!(config.get_validated_dn_for_username(ALICE).unwrap_err().to_string().contains("Error looking up DN"));
    assert!(config.get_validated_dn_with_groups(ALICE).is_err());
    assert!(config.get_validated_group_dn(None, &admins).unwrap_err().to_string().contains("Error looking up DN"));
}

#[test]
fn a_refused_group_search_fails_the_operations_that_list_groups() {
    let _e = clean();
    let directory = flaky(&[(GROUPS, 2)], false);
    let config = directory.config();
    let names = HashMap::from([(ALICE.to_string(), "alice".to_string())]);
    assert!(config.lookup_user_dn("alice").unwrap_err().to_string().contains("error finding groups"));
    assert!(config.get_validated_dn_with_groups("alice").is_err());
    assert!(config.bind("alice", "alicepw").is_err());
    assert!(config.lookup_group_memberships(&[ALICE.to_string()], &names).is_err());
}

#[test]
fn a_service_account_that_is_refused_after_the_user_bound_fails_the_bind() {
    let _e = clean();
    let directory = flaky(&[], true);
    let config = directory.config();
    let error = config.bind("alice", "alicepw").unwrap_err();
    assert!(error.to_string().contains("invalid credentials"), "{error}");
    assert!(!is_auth_error(&error), "{error}");
}

#[test]
fn a_refused_existence_check_fails_the_search_for_ineligible_users() {
    let _e = clean();
    let directory = flaky(&[(ALICE, 0)], false);
    let config = directory.config();
    assert!(config.get_non_eligible_user_dist_names(&[ALICE.to_string()]).is_err());
    // a name that is not a DN is missing from the directory, but cannot be reported
    let srv = Server::dir(testdir::standard());
    assert!(lookup(&srv).get_non_eligible_user_dist_names(&["not a dn".to_string()]).is_err());
}

#[test]
fn group_dns_can_be_validated_on_a_connection_the_caller_holds_and_need_a_group_base() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let mut test_found = lookup(&srv);
    let mut connection = test_found.ldap.open_connection().unwrap();
    test_found.ldap.lookup_bind(&mut connection).unwrap();
    let devs = format!("cn=devs,{GROUPS}");
    let (found, under) = test_found.get_validated_group_dn(Some(&mut connection), &devs).unwrap();
    assert!(under && found.is_some());
    // without a group base DN no group can be under one
    test_found.ldap.group_search_base_dist_names.clear();
    assert_eq!(test_found.get_validated_group_dn(Some(&mut connection), &devs).unwrap_err().to_string(), "no Base DNs given");
}

#[test]
fn the_lookup_refuses_values_that_are_not_boolean_and_works_without_a_ldap_section() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    for key in ["enable", "server_insecure", "server_starttls", "tls_skip_verify"] {
        let mut test_cfg = cfg(&[&lines(&srv.addr())]);
        test_cfg.get_mut(config::IDENTITY_LDAP_SUB_SYS).unwrap().get_mut("_").unwrap().set(key, "maybe");
        let (_, error) = ldap::lookup(&mut test_cfg, None);
        assert!(error.unwrap().to_string().contains("maybe"), "{key}");
    }
    // an explicit enable=off keeps the configuration disabled, enable=on enables it
    let mut test_cfg = cfg(&[&format!("{} enable=off", lines(&srv.addr()))]);
    assert!(!ldap::lookup(&mut test_cfg, None).0.enabled());
    let mut test_cfg = cfg(&[&format!("{} enable=on", lines(&srv.addr()))]);
    assert!(ldap::lookup(&mut test_cfg, None).0.enabled());
    // no LDAP entry in the configuration at all
    let (value, error) = ldap::lookup(&mut config::Config::default(), None);
    assert!(error.is_none() && !value.enabled());
    // a server address without a port: the whole address names the server of the certificate
    let mut test_cfg = cfg(&["identity_ldap server_addr=ldap.invalid server_insecure=on"]);
    let (value, error) = ldap::lookup(&mut test_cfg, None);
    assert!(error.is_some());
    assert_eq!(value.ldap.tls.unwrap().server_name, "ldap.invalid");
}

#[test]
fn a_directory_that_only_the_environment_describes_is_enabled_without_an_enable_flag() {
    let srv = Server::dir(testdir::standard());
    let group_filter = "(&(objectClass=groupOfNames)(member=%d))";
    let _e = env_with(&[
        ("S3LITE_IDENTITY_LDAP_SERVER_ADDR", &srv.addr()),
        ("S3LITE_IDENTITY_LDAP_SERVER_INSECURE", "on"),
        ("S3LITE_IDENTITY_LDAP_LOOKUP_BIND_DN", SVC_DN),
        ("S3LITE_IDENTITY_LDAP_LOOKUP_BIND_PASSWORD", crate::it_tests::testdir::SVC_PW),
        ("S3LITE_IDENTITY_LDAP_USER_DN_SEARCH_BASE_DN", PEOPLE),
        ("S3LITE_IDENTITY_LDAP_USER_DN_SEARCH_FILTER", "(uid=%s)"),
        ("S3LITE_IDENTITY_LDAP_GROUP_SEARCH_BASE_DN", GROUPS),
        ("S3LITE_IDENTITY_LDAP_GROUP_SEARCH_FILTER", group_filter),
    ]);
    let (value, error) = ldap::lookup(&mut cfg(&[]), None);
    assert!(error.is_none(), "{error:?}");
    assert!(value.enabled() && value.ldap.server_insecure && !value.ldap.server_start_tls);
    assert_eq!(value.bind("alice", "alicepw").unwrap().0.actual_dn, ALICE);
}
