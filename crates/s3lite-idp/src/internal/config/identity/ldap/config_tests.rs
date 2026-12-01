use super::*;
use crate::internal::config::settings_tests::{configured, lock_defaults};

#[test]
fn explicit_off_keeps_ldap_connection_settings_without_enabling_the_provider() {
    let roots = Arc::new(rustls::RootCertStore::empty());
    let mut config = Config {
        ldap: connection_config(
            "directory.example.org:636".into(),
            "ldaps".into(),
            Some(roots.clone()),
            false,
        ),
        ..Default::default()
    };
    let read = |key: &str| {
        match key {
            config::ENABLE => "off",
            SERVER_START_TLS => "on",
            LOOKUP_BIND_DN => "cn=svc,dc=example,dc=org",
            USER_DN_SEARCH_BASE_DN => "ou=people,dc=example,dc=org",
            USER_DN_SEARCH_FILTER => "(uid=%s)",
            USER_DN_ATTRIBUTES => "uid,cn",
            GROUP_SEARCH_BASE_DN => "ou=groups,dc=example,dc=org",
            GROUP_SEARCH_FILTER => "(member=%d)",
            _ => "",
        }
        .to_string()
    };
    assert!(apply_settings(&mut config, &read).unwrap());
    assert!(!config.enabled());
    assert!(config.ldap.server_start_tls);
    assert!(!config.ldap.server_insecure);
    assert_eq!(config.ldap.lookup_bind_dn, "cn=svc,dc=example,dc=org");
    assert_eq!(config.ldap.user_dn_search_base_dist_name, "ou=people,dc=example,dc=org");
    assert_eq!(config.ldap.user_dn_search_filter, "(uid=%s)");
    assert_eq!(config.ldap.user_dn_attributes, "uid,cn");
    assert_eq!(config.ldap.group_search_base_dist_name, "ou=groups,dc=example,dc=org");
    assert_eq!(config.ldap.group_search_filter, "(member=%d)");
    assert_eq!(config.get_expiry_duration("").unwrap(), Duration::from_secs(3600));
    assert_eq!(config.ldap.srv_record_name, "ldaps");
    let (config, error) = validated(config, true);
    assert!(error.is_none());
    assert!(!config.enabled());
    let tls = config.ldap.tls.unwrap();
    assert_eq!(tls.server_name, "directory.example.org");
    assert_eq!(tls.min_version, 0x0303);
    assert!(Arc::ptr_eq(tls.root_c_as.as_ref().unwrap(), &roots));

    let default_ldaps_port = connection_config("directory.example.org".into(), String::new(), None, true)
        .tls
        .unwrap();
    assert_eq!(default_ldaps_port.server_name, "directory.example.org");
    assert!(default_ldaps_port.insecure_skip_verify);
}

#[test]
fn invalid_connection_settings_disable_implicit_ldap_enablement_before_connecting() {
    let config = Config {
        ldap: connection_config("directory.example.org".into(), "invalid-srv-mode".into(), None, false),
        ..Default::default()
    };
    let (config, error) = validated(config, false);
    assert!(!config.enabled());
    assert!(error.unwrap().to_string().contains("SRV Record Name is invalid"));
}

#[test]
fn bad_trusted_proxy_reload_preserves_the_existing_ldap_allowlist() {
    let mut config = Config::default();
    assert!(!config.is_sts_trusted_proxy("192.0.2.11"));
    config.set_sts_trusted_proxies("192.0.2.0/24,2001:db8::/32").unwrap();
    assert!(config.is_sts_trusted_proxy("192.0.2.11"));
    assert!(config.is_sts_trusted_proxy("2001:db8::1"));
    assert!(!config.is_sts_trusted_proxy("198.51.100.5"));
    assert!(config.set_sts_trusted_proxies("198.51.100.5/33").is_err());
    assert!(config.is_sts_trusted_proxy("192.0.2.11"));
    assert!(!config.is_sts_trusted_proxy("198.51.100.5"));
}

#[test]
fn user_and_group_dns_belong_to_separate_configured_subtrees() {
    let mut config = Config {
        ldap: ldap::Config {
            enabled: true,
            server_addr: "directory.example.org:636".into(),
            lookup_bind_dn: "cn=svc,dc=example,dc=org".into(),
            user_dn_search_base_dist_name: "ou=People,dc=example,dc=org".into(),
            user_dn_search_filter: "(uid=%s)".into(),
            group_search_base_dist_name: "ou=Groups,dc=example,dc=org".into(),
            group_search_filter: "(member=%d)".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let validation = config.ldap.validate_offline();
    assert!(validation.is_ok(), "{validation}");
    let user = "cn=alice,ou=People,dc=example,dc=org";
    let group = "cn=backups,ou=Groups,dc=example,dc=org";
    assert!(config.is_ldap_user_dn(user));
    assert!(config.is_ldap_group_dn(group));
    assert!(!config.is_ldap_user_dn(group));
    assert!(!config.is_ldap_group_dn(user));
    assert!(!config.is_ldap_user_dn("alice"));
    assert!(!config.is_ldap_group_dn("backups"));
    assert!(config.parses_as_dn(user));
    assert!(!config.parses_as_dn("alice"));
}

#[test]
fn removing_old_ldap_keys_preserves_the_current_settings() {
    let mut server = config::Config::default();
    let values = |fields: &[(&str, &str)]| {
        config::KVS(
            fields
                .iter()
                .map(|(key, value)| config::KV {
                    key: (*key).into(),
                    value: (*value).into(),
                    ..Default::default()
                })
                .collect(),
        )
    };
    purge_removed_keys(&mut server);
    server.entry(config::IDENTITY_LDAP_SUB_SYS.into()).or_default().insert(
        config::DEFAULT.into(),
        values(&[
            ("sts_expiry", "1h"),
            ("username_format", "%s@example.org"),
            ("username_search_filter", "(uid=%s)"),
            (SERVER_ADDR, "directory.example.org:636"),
            (USER_DN_SEARCH_FILTER, "(mail=%s)"),
        ]),
    );
    purge_removed_keys(&mut server);

    let current = &server[config::IDENTITY_LDAP_SUB_SYS][config::DEFAULT];
    assert_eq!(current.0.len(), 2);
    assert!(enabled(current));
    assert_eq!(current.get_value(SERVER_ADDR), "directory.example.org:636");
    assert_eq!(current.get_value(USER_DN_SEARCH_FILTER), "(mail=%s)");
}

#[test]
fn ldap_settings_report_the_default_target_and_keep_explicit_disablement() {
    let _settings = lock_defaults();
    let mut saved = configured(config::IDENTITY_LDAP_SUB_SYS, &[(config::DEFAULT, &[
        (SERVER_ADDR, "directory.example.org:636"),
        (config::ENABLE, "off"),
        (TLS_SKIP_VERIFY, "off"),
        (USER_DN_SEARCH_FILTER, "(uid=%s)"),
    ])]);
    let (ldap, error) = lookup(&mut saved, None);
    assert!(error.is_none());
    assert!(!ldap.enabled());
    assert_eq!(ldap.ldap.server_addr, "directory.example.org:636");

    let entries = ldap.get_config_list(&saved).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, config::DEFAULT);
    assert_eq!(entries[0].type_, "ldap");
    assert!(!entries[0].enabled);
    let fields = ldap.get_config_info(&saved, config::DEFAULT).unwrap();
    assert!(fields.windows(2).all(|pair| pair[0].key < pair[1].key));
    let server = fields.iter().find(|field| field.key == SERVER_ADDR).unwrap();
    assert_eq!(server.value, "directory.example.org:636");
    assert!(server.is_cfg && !server.is_env);
    assert!(fields.iter().all(|field| field.key != SERVER_START_TLS));
    let error = ldap.get_config_info(&saved, "other-directory").unwrap_err();
    assert_eq!(error.to_string(), "provider configuration not found");
}

#[test]
fn lookup_disables_an_unconfigured_directory_and_rejects_invalid_settings() {
    let _settings = lock_defaults();
    let mut empty = configured(config::IDENTITY_LDAP_SUB_SYS, &[(config::DEFAULT, &[])]);
    let (ldap, error) = lookup(&mut empty, None);
    assert!(!enabled(&empty[config::IDENTITY_LDAP_SUB_SYS][config::DEFAULT]));
    assert!(error.is_none());
    assert!(!ldap.enabled());

    for (key, value) in [
        ("unknown-option", "1"),
        (TLS_SKIP_VERIFY, "sometimes"),
        (config::ENABLE, "sometimes"),
        (SERVER_INSECURE, "sometimes"),
        (SERVER_START_TLS, "sometimes"),
        (STS_TRUSTED_PROXIES, "192.0.2.0/33"),
    ] {
        let mut saved = configured(config::IDENTITY_LDAP_SUB_SYS, &[(config::DEFAULT, &[
            (SERVER_ADDR, "directory.example.org:636"),
            (key, value),
        ])]);
        let (ldap, error) = lookup(&mut saved, None);
        assert!(!ldap.enabled());
        assert!(error.is_some(), "lookup accepted {key}={value}");
    }
}

#[test]
fn ldap_sessions_validate_lifetime_and_dn_normalization_inputs() {
    let ldap = Config { sts_expiry_duration: Duration::from_secs(5400), ..Default::default() };
    assert_eq!(ldap.get_expiry_duration("").unwrap().as_secs(), 5400);
    assert_eq!(ldap.get_expiry_duration("900").unwrap(), MIN_LDAP_EXPIRY);
    assert_eq!(ldap.get_expiry_duration("31536000").unwrap(), MAX_LDAP_EXPIRY);
    for value in ["-1", "899", "31536001", "10m"] {
        let error = ldap.get_expiry_duration(value).unwrap_err();
        assert!(error.downcast_ref::<crate::internal::auth::CredentialError>().is_some());
    }

    let dn = "CN=Backup\\, West,OU=People,DC=example,DC=org";
    let normalized = ldap.quick_normalize_dn(dn);
    assert_eq!(normalized, crate::internal::pkg::ldap::normalize_dn(dn).unwrap());
    assert_eq!(ldap.decode_dn(dn), crate::internal::pkg::ldap::decode_dn(dn).unwrap());
    assert_eq!(ldap.quick_normalize_dn("backup"), "backup");
    let invalid_escape = r"CN=Backup\ZZ,OU=People,DC=example,DC=org";
    assert_eq!(ldap.decode_dn(invalid_escape), invalid_escape);
}
