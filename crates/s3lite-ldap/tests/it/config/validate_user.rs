use crate::fake::*;
use crate::{dnsstub, testdir, tls};
use crate::testdir::{ALICE, BOB, GROUPS, PEOPLE, PEOPLE2, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::{go_ldap, ldap};
use s3lite_ldap::pkg::ldap::{Config, TlsConfig, Validation, dns_srv};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use crate::config::constants::GROUP_FILTER;
use crate::config::connect_srv::{cfg, closed_addr, expect_ok, verdict};

// ------------------------------------------------------------------------------------------------
// Validate
// ------------------------------------------------------------------------------------------------

#[test]
fn validate_accepts_a_good_configuration_and_records_the_server_dns() {
    let srv = Server::dir(testdir::standard());
    let mut config = cfg(&srv);
    config.user_dn_search_base_dist_name = format!(" {} ; {} ;", PEOPLE.to_uppercase(), PEOPLE2);
    let ensure_valid = config.ensure_valid();
    expect_ok(&ensure_valid);
    assert_eq!(ensure_valid.detail, "");
    assert_eq!(ensure_valid.error(), "");
    let bases = config.get_user_dn_search_base_dist_names();
    assert_eq!(bases.len(), 2);
    assert_eq!(bases[0].original, PEOPLE.to_uppercase());
    assert_eq!(bases[0].server_dn, PEOPLE, "the server's spelling is the canonical one");
    assert_eq!(bases[0].parsed.string(), PEOPLE);
    assert_eq!(bases[1].server_dn, PEOPLE2);
    assert_eq!(config.get_user_dn_attributes_list(), vec!["cn", "mail"]);
    assert_eq!(config.get_group_search_base_dist_names()[0].original, GROUPS);
    // idempotent
    expect_ok(&config.ensure_valid());
    assert_eq!(config.get_user_dn_search_base_dist_names().len(), 2);

    // every base was checked with a base-object search for its own DN
    let base_searches: Vec<(String, i64, String, Vec<String>)> = srv
        .searches()
        .into_iter()
        .filter_map(|item| match item {
            Op::Search { base, scope, filter, attrs, .. } => Some((base, scope, filter.to_string(), attrs)),
            _ => None,
        })
        .take(3)
        .collect();
    let want = |text: &str| (text.to_string(), 0, "(objectClass=*)".to_string(), vec!["1.1".to_string()]);
    assert_eq!(base_searches, vec![want(&PEOPLE.to_uppercase()), want(PEOPLE2), want(GROUPS)]);
    assert_eq!(srv.binds()[0], (SVC_DN.to_string(), SVC_PW.to_string()));
}

#[test]
fn validate_skips_what_is_not_configured() {
    let srv = Server::dir(testdir::standard());
    let mut disabled = Config { server_addr: srv.addr(), ..Default::default() };
    let ensure_valid = disabled.ensure_valid();
    expect_ok(&ensure_valid);
    assert_eq!(ensure_valid.detail, "Config is not enabled");
    assert!(srv.requests().is_empty() && *srv.connections.lock().unwrap() == 0);

    let mut config = cfg(&srv);
    config.group_search_base_dist_name = String::new();
    config.group_search_filter = String::new();
    expect_ok(&config.ensure_valid());
    assert!(config.get_group_search_base_dist_names().is_empty());
    config.user_dn_attributes = String::new();
    expect_ok(&config.ensure_valid());
    assert!(config.get_user_dn_attributes_list().is_empty());
}

#[test]
fn validate_connection_parameters() {
    let mut config = Config { enabled: true, ..Default::default() };
    let ensure_valid = config.ensure_valid();
    assert_eq!((ensure_valid.result, ensure_valid.detail.as_str(), ensure_valid.suggestion.as_str()), (ldap::CONNECTION_PARAM_MISCONFIGURED, "Address is empty", "Set a server address."));
    config.server_addr = "x:389".into();
    config.srv_record_name = "dns".into();
    let ensure_valid = config.ensure_valid();
    assert_eq!((ensure_valid.result, ensure_valid.detail.as_str()), (ldap::CONNECTION_PARAM_MISCONFIGURED, "SRV Record Name is invalid"));
    assert!(ensure_valid.suggestion.contains("\"ldap\", \"ldaps\" or \"on\""));

    config.srv_record_name = String::new();
    config.server_insecure = true;
    config.server_addr = closed_addr();
    let ensure_valid = config.ensure_valid();
    assert_eq!(ensure_valid.result, ldap::CONNECTIVITY_ERROR);
    assert!(ensure_valid.detail.starts_with("Could not connect to LDAP server: "), "{}", ensure_valid.detail);
    assert_eq!(ensure_valid.err_cause.as_deref(), Some(ensure_valid.detail.trim_start_matches("Could not connect to LDAP server: ")));
    assert!(ensure_valid.suggestion.contains("(4) SRV Record lookup if given"));
    let text = ensure_valid.format_error();
    assert!(text.starts_with("Result: LDAP Server Connection Error\nDetail: Could not connect"), "{}", text);
    assert!(text.contains("\nSuggestion: Check:\n") && text.contains("\nDue to: "), "{}", text);
}

#[test]
fn validate_lookup_bind() {
    let srv = Server::dir(testdir::standard());
    let mut config = cfg(&srv);
    config.lookup_bind_dn = String::new();
    let ensure_valid = config.ensure_valid();
    assert_eq!((ensure_valid.result, ensure_valid.detail.as_str()), (ldap::LOOKUP_BIND_ERROR, "Lookup Bind UserDN not specified"));
    assert!(srv.binds().is_empty(), "no bind is attempted without a DN");

    let mut config = cfg(&srv);
    config.lookup_bind_password = "wrong".into();
    let ensure_valid = config.ensure_valid();
    assert_eq!(ensure_valid.result, ldap::LOOKUP_BIND_ERROR);
    assert_eq!(ensure_valid.detail, "Error connecting as LDAP Lookup Bind user: ldap lookup bind user invalid credentials error: LDAP Result Code 49 \"Invalid Credentials\": invalid credentials");
    assert_eq!(ensure_valid.err_cause.as_deref(), Some("ldap lookup bind user invalid credentials error: LDAP Result Code 49 \"Invalid Credentials\": invalid credentials"));
    assert_eq!(ensure_valid.suggestion, "Check LDAP Lookup Bind user credentials and if user is allowed to login");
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
        let mut config = cfg(&srv);
        config.user_dn_search_base_dist_name = base.into();
        let (kind, detail) = verdict(&mut config);
        assert_eq!((kind, detail.as_str()), (ldap::USER_SEARCH_PARAMS_MISCONFIGURED, want.as_str()), "{:?}", base);
    }
    // a failed base lookup resets the computed list
    let mut config = cfg(&srv);
    expect_ok(&config.ensure_valid());
    assert_eq!(config.get_user_dn_search_base_dist_names().len(), 1);
    config.user_dn_search_base_dist_name = "ou=nonexistent,dc=example,dc=org".into();
    assert_eq!(config.ensure_valid().result, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(config.get_user_dn_search_base_dist_names().is_empty());

    // the lookup itself fails
    let failing = Server::dir(testdir::standard().fail_search(PEOPLE, 0, 53));
    let mut config = cfg(&failing);
    let (kind, detail) = verdict(&mut config);
    assert_eq!(kind, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
    assert_eq!(detail, format!("UserDN search base DN failed to validate/parse: base DN `{}` lookup failed: ldap client: LDAP Result Code 53 \"Unwilling To Perform\": search failed", PEOPLE));

    // the server answers with an entry whose DN does not parse
    let bad = Server::plain(|item| match &item.op {
        Op::Bind { .. } => vec![bind_result(item.id, 0, "")],
        _ => vec![entry(item.id, "zzz", &[]), done(item.id, 0, "")],
    });
    let mut config = cfg(&bad);
    let (kind, detail) = verdict(&mut config);
    assert_eq!(kind, ldap::USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(detail.contains("DN (zzz) parse failure"), "{}", detail);

    // a base search that returns two entries
    let two = Server::plain(|item| match &item.op {
        Op::Bind { .. } => vec![bind_result(item.id, 0, "")],
        _ => vec![entry(item.id, ALICE, &[]), entry(item.id, BOB, &[]), done(item.id, 0, "")],
    });
    let mut config = cfg(&two);
    let (_, detail) = verdict(&mut config);
    assert!(detail.contains("multiple DNs found for ou=people,dc=example,dc=org - this should not happen for a base object search"), "{}", detail);
}

#[test]
fn validate_user_attributes_and_filter() {
    let srv = Server::dir(testdir::standard());
    let token = |attributes: &str, filter: &str| {
        let mut config = cfg(&srv);
        config.user_dn_attributes = attributes.into();
        config.user_dn_search_filter = filter.into();
        verdict(&mut config)
    };
    let user = ldap::USER_SEARCH_PARAMS_MISCONFIGURED;
    assert_eq!(token("cn,1bad", "(uid=%s)"), (user, "UserDN attributes `cn,1bad` are invalid: attribute name `1bad` is invalid".into()));
    assert_eq!(token("cn, a b", "(uid=%s)").1, "UserDN attributes `cn, a b` are invalid: attribute name `a b` is invalid");
    assert_eq!(token("cn,sn-2,uid", "(uid=%s)").0, ldap::CONFIG_OK);
    assert_eq!(token("cn", ""), (user, "UserDN search filter is empty".into()));
    assert_eq!(token("cn", "(uid=%d)"), (user, "User DN search filter contains `%d`".into()));
    assert_eq!(token("cn", "(uid=x)"), (user, "User DN search filter does not contain `%s`".into()));
    assert_eq!(
        token("cn", "(uid=%s"),
        (user, "User DN search filter `(uid=%s` failed to compile: LDAP Result Code 201 \"Filter Compile Error\": ldap: unexpected end of filter".into())
    );
    assert_eq!(token("cn", "(&(uid=%s)(objectClass=*))").0, ldap::CONFIG_OK);
}

#[test]
fn validate_group_search() {
    let srv = Server::dir(testdir::standard());
    let token = |base: &str, filter: &str| {
        let mut config = cfg(&srv);
        config.group_search_base_dist_name = base.into();
        config.group_search_filter = filter.into();
        verdict(&mut config)
    };
    let grp = ldap::GROUP_SEARCH_PARAMS_MISCONFIGURED;
    assert_eq!(token(GROUPS, "").0, grp);
    assert_eq!(token(GROUPS, ""), (grp, "Group Search Filter is required.".into()));
    assert_eq!(token("", GROUP_FILTER), (grp, "Group Search Base DN is required.".into()));
    assert_eq!(token(" ; ", "(member=%d)").1, "Group Search Base DN is required.");
    assert_eq!(token("ou=missing,dc=example,dc=org", GROUP_FILTER), (grp, "Group Search Base DN failed to parse: base DN `ou=missing,dc=example,dc=org` not found in the LDAP server".into()));
    assert_eq!(
        token(&format!("{};cn=devs,{}", GROUPS, GROUPS), GROUP_FILTER),
        (grp, format!("Group Search Base DN `{}` is an ancestor of `cn=devs,{}`", GROUPS, GROUPS))
    );
    assert_eq!(token(GROUPS, "(member=x)"), (grp, "GroupSearchFilter must contain at least one of \"%s\" or \"%d\"".into()));
    assert_eq!(
        token(GROUPS, "(member=%d"),
        (grp, "Group DN search filter `(member=%d` failed to compile: LDAP Result Code 201 \"Filter Compile Error\": ldap: unexpected end of filter".into())
    );
    assert_eq!(token(GROUPS, "(memberUid=%s)").0, ldap::CONFIG_OK);
    assert_eq!(token(GROUPS, "(member=%d)").0, ldap::CONFIG_OK);
}

#[test]
fn validate_resets_the_group_list_on_failure() {
    let srv = Server::dir(testdir::standard());
    let mut config = cfg(&srv);
    expect_ok(&config.ensure_valid());
    assert_eq!(config.get_group_search_base_dist_names().len(), 1);
    config.group_search_base_dist_name = "ou=missing,dc=example,dc=org".into();
    assert_eq!(config.ensure_valid().result, ldap::GROUP_SEARCH_PARAMS_MISCONFIGURED);
    assert!(config.get_group_search_base_dist_names().is_empty());
}
