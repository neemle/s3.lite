use crate::fake::*;
use crate::{dnsstub, testdir, tls};
use crate::testdir::{ALICE, BOB, GROUPS, PEOPLE, PEOPLE2, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::{go_ldap, ldap};
use s3lite_ldap::pkg::ldap::{Config, TlsConfig, Validation, dns_srv};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::config::constants::GROUP_FILTER;
use crate::config::connect_srv::{cfg, expect_ok, srv_cfg, with_resolver};

#[test]
fn validate_offline_never_connects() {
    let mut config = Config {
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
    let validate_offline = config.validate_offline();
    expect_ok(&validate_offline);
    let bases = config.get_user_dn_search_base_dist_names();
    assert_eq!((bases[0].original.as_str(), bases[0].server_dn.as_str()), (PEOPLE, ""), "no server, no server DN");
    assert_eq!(bases[0].parsed.string(), PEOPLE);
    assert_eq!(config.get_user_dn_attributes_list(), vec!["cn"]);

    config.user_dn_search_base_dist_name = "not a dn".into();
    let validate_offline = config.validate_offline();
    assert_eq!(validate_offline.result, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
    assert_eq!(validate_offline.detail, "UserDN search base DN failed to validate/parse: unexpectedly failed to parse DN `not a dn`: DN ended with incomplete type, value pair");
    config.user_dn_search_base_dist_name = PEOPLE.into();
    config.group_search_base_dist_name = "=".into();
    assert_eq!(config.validate_offline().result, ldap::GROUP_SEARCH_PARAMS_MISCONFIGURED);
    config.group_search_base_dist_name = GROUPS.into();
    config.lookup_bind_dn = String::new();
    assert_eq!(config.validate_offline().result, ldap::LOOKUP_BIND_ERROR);
    config.enabled = false;
    expect_ok(&config.validate_offline());
    config.enabled = true;
    config.server_addr = String::new();
    assert_eq!(config.validate_offline().result, ldap::CONNECTION_PARAM_MISCONFIGURED);
}

// ------------------------------------------------------------------------------------------------
// ValidateLookup
// ------------------------------------------------------------------------------------------------

#[test]
fn validate_lookup_returns_dn_attributes_and_groups() {
    let srv = Server::dir(testdir::standard());
    let mut config = cfg(&srv);
    let (res, value) = config.validate_lookup("alice");
    expect_ok(&value);
    assert_eq!((value.result, value.detail.as_str()), (ldap::CONFIG_OK, "User lookup done."));
    let test_res = res.expect("a result");
    assert_eq!(test_res.dn, ALICE);
    assert_eq!(test_res.dn_attributes.get("cn"), Some(&vec!["Alice A".to_string()]));
    assert_eq!(test_res.group_dn_memberships, vec!["cn=admins,ou=groups,dc=example,dc=org", "cn=devs,ou=groups,dc=example,dc=org"]);
    assert_eq!(*srv.connections.lock().unwrap(), 2, "one connection to validate, one to look up");

    let (res, value) = config.validate_lookup("");
    assert!(res.is_none());
    assert_eq!((value.result, value.detail.as_str(), value.suggestion.as_str()), (ldap::USER_DN_LOOKUP_ERROR, "Provided username is empty", ""));
    assert_eq!(value.error(), "User DN Lookup Error: Provided username is empty");
}

#[test]
fn validate_lookup_stops_at_an_invalid_configuration() {
    let srv = Server::dir(testdir::standard());
    let mut config = cfg(&srv);
    config.user_dn_search_filter = "(uid=x)".into();
    let (res, value) = config.validate_lookup("alice");
    assert!(res.is_none());
    assert_eq!(value.result, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
}

#[test]
fn validate_lookup_failure_modes() {
    // the directory is gone after the configuration was validated
    let srv = Server::dir_limited(testdir::standard(), 1);
    let mut config = cfg(&srv);
    let (res, value) = config.validate_lookup("alice");
    assert!(res.is_none());
    assert_eq!(value.result, ldap::CONNECTIVITY_ERROR);
    assert!(value.detail.starts_with("Could not connect to LDAP server: "), "{}", value.detail);
    assert!(value.suggestion.contains("(3) LDAP server's TLS certificate is trusted") && !value.suggestion.contains("SRV"), "{}", value.suggestion);
    assert!(value.err_cause.is_some());

    // the lookup bind works for the validation and fails for the lookup
    let directory = testdir::standard();
    let binds = Arc::new(AtomicUsize::new(0));
    let b2 = binds;
    let srv = Server::plain(move |item| {
        if matches!(item.op, Op::Bind { .. }) && b2.fetch_add(1, Ordering::SeqCst) >= 1 {
            return vec![bind_result(item.id, 49, "password changed")];
        }
        directory.handle(item)
    });
    let mut config = cfg(&srv);
    let (res, value) = config.validate_lookup("alice");
    assert!(res.is_none());
    assert_eq!(value.result, ldap::LOOKUP_BIND_ERROR);
    assert!(value.detail.contains("password changed"), "{}", value.detail);

    // the user search fails, the user does not exist, the group search fails
    let cases = [
        (testdir::standard().fail_search(PEOPLE, 2, 53), "alice", ldap::USER_DN_LOOKUP_ERROR, "Got an error when looking up user (alice) DN: LDAP Result Code 53 \"Unwilling To Perform\": search failed"),
        (testdir::standard(), "nobody", ldap::USER_DN_LOOKUP_ERROR, "Got an error when looking up user (nobody) DN: user DN not found for: nobody"),
    ];
    for (directory, user, kind, detail) in cases {
        let srv = Server::dir(directory);
        let (res, value) = cfg(&srv).validate_lookup(user);
        assert!(res.is_none());
        assert_eq!((value.result, value.detail.as_str()), (kind, detail));
        assert_eq!(value.err_cause.as_deref(), Some(detail.trim_start_matches(&format!("Got an error when looking up user ({}) DN: ", user))));
    }
    let srv = Server::dir(testdir::standard().fail_search(GROUPS, 2, 53));
    let (res, value) = cfg(&srv).validate_lookup("alice");
    assert!(res.is_none());
    assert_eq!(value.result, ldap::GROUP_MEMBERSHIPS_LOOKUP_ERROR);
    assert!(value.detail.starts_with(&format!("Got an error when looking up groups for user(=>alice, dn=>{}): error finding groups of {}", ALICE, ALICE)), "{}", value.detail);
    assert!(value.suggestion.contains("group search filter or group search base DN"));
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

#[test]
fn the_three_srv_record_names_pass_the_parameter_check() {
    let srv = Server::dir(testdir::standard());
    let stub = dnsstub::stub(vec![(1, 1, srv.port, "localhost.".into())], 0);
    with_resolver(stub, |item| {
        for mode in ["ldap", "ldaps", "on"] {
            let validation = srv_cfg(mode, &item).ensure_valid();
            assert_ne!(validation.detail, "SRV Record Name is invalid", "{mode}");
        }
    });
}
