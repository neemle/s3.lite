//! LDAP identity (`identity::ldap`): configuration lookup from KVS and environment, binds, DN validation, group
//! lookups and expiry rules, against the fake LDAP server of `s3lite-ldap`'s tests (shared through `#[path]`).
use crate::common::{cfg, clean, env_with, without_defaults};
use crate::fake::Server;
use crate::testdir::{self, ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::ldap::{self, is_auth_error};
use std::collections::HashMap;
use std::time::Duration;

const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";

pub fn lines(address: &str) -> String {
    format!(
        "identity_ldap server_addr={address} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} \
         user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" user_dn_attributes=\"cn, mail\" \
         group_search_base_dn=\"{GROUPS}\" group_search_filter=\"{GROUP_FILTER}\""
    )
}

pub fn lookup(srv: &Server) -> ldap::Config {
    let mut test_cfg = cfg(&[&lines(&srv.addr())]);
    let (value, error) = ldap::lookup(&mut test_cfg, None);
    assert!(error.is_none(), "{error:?}");
    value
}

fn sorted(mut texts: Vec<String>) -> Vec<String> {
    texts.sort();
    texts
}

#[test]
fn lookup_builds_an_enabled_configuration_from_the_stored_values() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    assert!(config.enabled());
    assert_eq!(config.ldap.server_addr, srv.addr());
    assert!(config.ldap.server_insecure && !config.ldap.server_start_tls);
    assert_eq!(config.ldap.lookup_bind_dn, SVC_DN);
    assert_eq!(config.ldap.user_dn_search_filter, "(uid=%s)");
    assert_eq!(config.get_expiry_duration("").unwrap(), Duration::from_secs(3600));
    // the TLS settings carry the server name, the legacy-compatible cipher list and no verification bypass
    let tls = config.ldap.tls.as_ref().unwrap();
    assert_eq!(tls.server_name, "127.0.0.1");
    assert_eq!(tls.cipher_suites, s3lite_tlskit::tls_ciphers_backward_compatible());
    assert!(!tls.insecure_skip_verify);
}

#[test]
fn lookup_applies_the_environment_and_the_skip_verify_flag() {
    let srv = Server::dir(testdir::standard());
    let _e = env_with(&[
        ("S3LITE_IDENTITY_LDAP_TLS_SKIP_VERIFY", "on"),
        ("S3LITE_IDENTITY_LDAP_STS_TRUSTED_PROXIES", "10.0.0.0/8,192.168.1.5"),
        ("S3LITE_IDENTITY_LDAP_SERVER_ADDR", &srv.addr()),
    ]);
    let mut test_cfg = cfg(&[&lines("127.0.0.1:1")]);
    let (value, error) = ldap::lookup(&mut test_cfg, None);
    assert!(error.is_none(), "{error:?}");
    assert_eq!(value.ldap.server_addr, srv.addr(), "the environment wins over the stored address");
    assert!(value.ldap.tls.as_ref().unwrap().insecure_skip_verify);
    assert!(value.is_sts_trusted_proxy("10.1.2.3") && value.is_sts_trusted_proxy("192.168.1.5"));
    assert!(!value.is_sts_trusted_proxy("192.168.1.6") && !value.is_sts_trusted_proxy("11.0.0.1"));
}

#[test]
fn lookup_reports_invalid_values_and_disables_the_configuration() {
    let _e = clean();
    // nothing configured: disabled, no error
    let mut test_cfg = cfg(&[]);
    let (value, error) = ldap::lookup(&mut test_cfg, None);
    assert!(error.is_none() && !value.enabled());

    let srv = Server::dir(testdir::standard());
    for (extra, want) in [
        ("server_starttls=perhaps", "perhaps"),
        ("tls_skip_verify=nah", "nah"),
        ("sts_trusted_proxies=not-an-ip", "trusted proxy"),
    ] {
        let mut test_cfg = cfg(&[&format!("{} {extra}", lines(&srv.addr()))]);
        let (_, error) = ldap::lookup(&mut test_cfg, None);
        let message = error.unwrap_or_else(|| panic!("{extra} must fail")).to_string();
        assert!(message.contains(want), "{extra}: {message}");
    }
    // a server without the search settings does not validate: the configuration ends up disabled
    let mut test_cfg = cfg(&[&format!("identity_ldap server_addr={} server_insecure=on", srv.addr())]);
    let (value, error) = ldap::lookup(&mut test_cfg, None);
    assert!(error.is_some());
    assert!(!value.enabled());
}

#[test]
fn removed_keys_are_dropped_silently_and_unknown_keys_fail() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let mut test_cfg = cfg(&[&lines(&srv.addr())]);
    test_cfg.get_mut(config::IDENTITY_LDAP_SUB_SYS).unwrap().get_mut("_").unwrap().set("sts_expiry", "1h");
    let (value, error) = ldap::lookup(&mut test_cfg, None);
    assert!(error.is_none(), "{error:?}");
    assert!(value.enabled());
    test_cfg.get_mut(config::IDENTITY_LDAP_SUB_SYS).unwrap().get_mut("_").unwrap().set("bogus_key", "1");
    let (_, error) = ldap::lookup(&mut test_cfg, None);
    assert!(error.unwrap().to_string().contains("bogus_key"));
}

#[test]
fn bind_authenticates_the_user_and_lists_the_group_dns() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    let (res, groups) = config.bind("alice", "alicepw").unwrap();
    assert_eq!(res.actual_dn, ALICE);
    assert_eq!(res.norm_dn, ALICE);
    assert_eq!(res.attributes["cn"], vec!["Alice A"]);
    assert_eq!(sorted(groups), vec![format!("cn=admins,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
    // the user's own bind happened with the found DN and the given password, between two lookup binds
    let binds = srv.binds();
    // (the first bind is the one of the configuration validation done by `Lookup`)
    let order: Vec<&str> = binds.iter().skip(1).map(|item| item.0.as_str()).collect();
    assert_eq!(order, vec![SVC_DN, ALICE, SVC_DN]);
    assert_eq!(binds[2].1, "alicepw");
}

#[test]
fn bind_failures_are_marked_as_authentication_errors() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    let error = config.bind("alice", "wrong").unwrap_err();
    assert!(is_auth_error(&error), "{error}");
    assert!(error.to_string().contains("LDAP auth failed for DN uid=alice"), "{error}");
    let error = config.bind("nobody", "x").unwrap_err();
    assert!(is_auth_error(&error), "{error}");
    assert!(error.to_string().contains("Unable to find user DN"), "{error}");
    // an unreachable directory is an upstream outage, not an authentication failure
    let mut dead = lookup(&srv);
    dead.ldap.server_addr = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let error = dead.bind("alice", "alicepw").unwrap_err();
    assert!(!is_auth_error(&error), "{error}");
}

#[test]
fn user_dn_and_groups_are_looked_up_by_short_name() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    let (res, groups) = config.lookup_user_dn("bob").unwrap();
    assert_eq!(res.actual_dn, BOB);
    assert_eq!(sorted(groups), vec![format!("cn=Ops Team,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
    let error = config.lookup_user_dn("zed").unwrap_err().to_string();
    assert!(error.starts_with("Unable to find user DN"), "{error}");
}

#[test]
fn validated_dn_accepts_short_names_and_dns_under_the_base() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    assert_eq!(config.get_validated_dn_for_username("alice").unwrap().unwrap().actual_dn, ALICE);
    assert_eq!(config.get_validated_dn_for_username(ALICE).unwrap().unwrap().actual_dn, ALICE);
    assert!(config.get_validated_dn_for_username("nobody").unwrap().is_none());
    // a DN that exists but is outside the user base DN is treated as not found
    assert!(config.get_validated_dn_for_username(&format!("cn=admins,{GROUPS}")).unwrap().is_none());
    // a DN under the base that does not exist
    assert!(config.get_validated_dn_for_username("uid=ghost,ou=people,dc=example,dc=org").unwrap().is_none());
}

#[test]
fn validated_dn_with_groups_follows_the_same_rules() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    let (res, groups) = config.get_validated_dn_with_groups("alice").unwrap().unwrap();
    assert_eq!(res.actual_dn, ALICE);
    assert_eq!(sorted(groups), vec![format!("cn=admins,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
    assert!(config.get_validated_dn_with_groups("nobody").unwrap().is_none());
    // with a full DN the group filter has no username to substitute
    let (res, groups) = config.get_validated_dn_with_groups(BOB).unwrap().unwrap();
    assert_eq!(res.actual_dn, BOB);
    assert_eq!(sorted(groups), vec![format!("cn=Ops Team,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
    let error = config.get_validated_dn_with_groups(&format!("cn=admins,{GROUPS}")).unwrap_err().to_string();
    assert!(error.starts_with("Unable to find user DN"), "{error}");
}

#[test]
fn group_dns_are_validated_against_the_group_base() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    let (res, under) = config.get_validated_group_dn(None, &format!("cn=admins,{GROUPS}")).unwrap();
    assert!(under && res.unwrap().actual_dn == format!("cn=admins,{GROUPS}"));
    let (res, under) = config.get_validated_group_dn(None, ALICE).unwrap();
    assert!(!under && res.is_some(), "exists, but not under the group base DN");
    let (res, under) = config.get_validated_group_dn(None, &format!("cn=missing,{GROUPS}")).unwrap();
    assert!(!under && res.is_none());
}

#[test]
fn dn_helpers_classify_and_normalize() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    assert!(config.parses_as_dn(ALICE) && !config.parses_as_dn("alice"));
    assert!(config.is_ldap_user_dn(ALICE) && !config.is_ldap_user_dn(&format!("cn=admins,{GROUPS}")) && !config.is_ldap_user_dn("alice"));
    assert!(config.is_ldap_group_dn(&format!("cn=admins,{GROUPS}")) && !config.is_ldap_group_dn(ALICE) && !config.is_ldap_group_dn("admins"));
    // attribute types are lower-cased and blanks removed, values keep their spelling
    assert_eq!(config.quick_normalize_dn("UID=Alice, OU=People,DC=Example,DC=Org"), "uid=Alice,ou=People,dc=Example,dc=Org");
    assert_eq!(config.quick_normalize_dn("not a dn"), "not a dn");
    assert_eq!(config.decode_dn("uid=al\\69ce,dc=x"), "uid=alice,dc=x");
    // an escape that no character follows cannot be decoded: the input comes back
    assert_eq!(config.decode_dn("uid=bad\\zz,dc=x"), "uid=bad\\zz,dc=x");
}

#[test]
fn users_missing_from_the_directory_are_reported_as_not_eligible() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    let ghost = "UID=Ghost,OU=People,DC=Example,DC=Org";
    let gone = config.get_non_eligible_user_dist_names(&[ALICE.to_string(), ghost.to_string(), BOB.to_string()]).unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].to_lowercase(), "uid=ghost,ou=people,dc=example,dc=org");
    assert!(config.get_non_eligible_user_dist_names(&[]).unwrap().is_empty());
}

#[test]
fn group_memberships_are_listed_per_user_dn() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    let names = HashMap::from([(ALICE.to_string(), "alice".to_string()), (BOB.to_string(), "bob".to_string())]);
    let group_memberships = config.lookup_group_memberships(&[ALICE.to_string(), BOB.to_string()], &names).unwrap();
    assert_eq!(group_memberships.len(), 2);
    assert_eq!(group_memberships[ALICE].to_slice().len(), 2);
    assert!(group_memberships[ALICE].includes(format!("cn=admins,{GROUPS}")));
    assert_eq!(sorted(group_memberships[BOB].to_slice()), vec![format!("cn=Ops Team,{GROUPS}"), format!("cn=devs,{GROUPS}")]);
}

#[test]
fn the_sts_expiry_is_bounded_between_fifteen_minutes_and_a_year() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let config = lookup(&srv);
    assert_eq!(config.get_expiry_duration("").unwrap(), Duration::from_secs(3600));
    assert_eq!(config.get_expiry_duration("900").unwrap(), Duration::from_secs(900));
    assert_eq!(config.get_expiry_duration("31536000").unwrap(), Duration::from_secs(31_536_000));
    for bad in ["899", "31536001", "x", "-1", ""].iter().filter(|item| !item.is_empty()) {
        assert!(config.get_expiry_duration(bad).is_err(), "{bad}");
    }
}

#[test]
fn config_list_and_info_describe_the_default_configuration() {
    let _e = clean();
    let srv = Server::dir(testdir::standard());
    let test_cfg = cfg(&[&lines(&srv.addr())]);
    let config = lookup(&srv);
    let list = config.get_config_list(&test_cfg).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].type_.as_str(), list[0].name.as_str(), list[0].enabled), ("ldap", "_", true));
    let info = config.get_config_info(&test_cfg, "_").unwrap();
    let keys: Vec<&str> = info.iter().map(|i| i.key.as_str()).collect();
    assert!(keys.windows(2).all(|w| w[0] <= w[1]), "sorted: {keys:?}");
    let by = |k: &str| info.iter().find(|i| i.key == k).unwrap_or_else(|| panic!("missing {k}"));
    assert_eq!(by("server_addr").value, srv.addr());
    assert!(by("server_addr").is_cfg && !by("server_addr").is_env);
    assert_eq!(config.get_config_info(&test_cfg, "other").unwrap_err().to_string(), "provider configuration not found");
}

#[test]
fn the_legacy_v33_settings_migrate_into_the_default_target() {
    let _e = clean();
    let mut test_cfg = cfg(&[]);
    let old = ldap::LegacyConfig { enabled: false, server_addr: "ignored:1".into(), ..Default::default() };
    ldap::set_identity_ldap(&mut test_cfg, old);
    assert_eq!(test_cfg.kv(config::IDENTITY_LDAP_SUB_SYS, "_").get_value("server_addr"), "");
    let old = ldap::LegacyConfig {
        enabled: true,
        server_addr: "ldap.example.org:636".into(),
        group_search_filter: "(member=%d)".into(),
        group_search_base_dist_name: GROUPS.into(),
        user_dn_search_filter: "(uid=%s)".into(),
        ..Default::default()
    };
    ldap::set_identity_ldap(&mut test_cfg, old);
    let kv = test_cfg.kv(config::IDENTITY_LDAP_SUB_SYS, "_");
    assert_eq!(kv.get_value("server_addr"), "ldap.example.org:636");
    assert_eq!(kv.get_value("group_search_filter"), "(member=%d)");
    assert_eq!(kv.get_value("group_search_base_dn"), GROUPS);
    assert!(ldap::enabled(kv));
    let json: ldap::LegacyConfig = serde_json::from_str(r#"{"enabled":true,"serverAddr":"a:1","lookupBindDN":"cn=x"}"#).unwrap();
    assert_eq!((json.server_addr.as_str(), json.lookup_bind_dn.as_str()), ("a:1", "cn=x"));
    // the legacy settings are written back the way they were read
    let written = serde_json::to_value(json.clone()).unwrap();
    assert_eq!((written["serverAddr"].as_str(), written["lookupBindDN"].as_str()), (Some("a:1"), Some("cn=x")));
}

#[test]
fn only_authentication_failures_of_a_bind_are_auth_errors() {
    let plain = anyhow::anyhow!("boom");
    assert!(!is_auth_error(&plain));
    assert!(!is_auth_error(&plain.context("while binding")));
}

#[test]
fn describing_the_configuration_fails_without_registered_defaults() {
    let held = clean();
    let srv = Server::dir(testdir::standard());
    let test_config = lookup(&srv);
    let test_cfg = cfg(&[&lines(&srv.addr())]);
    without_defaults(&held, config::IDENTITY_LDAP_SUB_SYS, || {
        assert!(test_config.get_config_info(&test_cfg, "_").is_err());
    });
}
