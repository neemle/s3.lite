use crate::common::{cfg, clean, env_with, without_defaults};
use crate::fake::Server;
use crate::testdir;
use crate::testdir::{ALICE, BOB, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::ldap;
use s3lite_idp::internal::config::identity::ldap::is_auth_error;
use std::collections::HashMap;
use std::time::Duration;
use crate::ldap::are_dn::{lines, lookup};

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
