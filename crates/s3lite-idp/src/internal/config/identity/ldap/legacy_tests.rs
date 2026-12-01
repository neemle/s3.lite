use super::*;

#[test]
fn legacy_ldap_migration_keeps_enabled_directory_settings_only() {
    let mut server = config::Config::default();
    let mut directory = LegacyConfig {
        server_addr: "ldap.example.org:636".into(),
        lookup_bind_dn: "cn=lookup,dc=example,dc=org".into(),
        lookup_bind_password: "migration-fixture-password".into(),
        user_dn_search_base_dist_name: "ou=people,dc=example,dc=org".into(),
        user_dn_search_filter: "(uid=%s)".into(),
        ..Default::default()
    };
    set_identity_ldap(&mut server, directory.clone());
    assert!(server.sub(config::IDENTITY_LDAP_SUB_SYS).is_empty());

    directory.enabled = true;
    set_identity_ldap(&mut server, directory);
    let settings = server.kv(config::IDENTITY_LDAP_SUB_SYS, config::DEFAULT);
    assert_eq!(settings.get_value(SERVER_ADDR), "ldap.example.org:636");
    assert_eq!(settings.get_value(LOOKUP_BIND_DN), "cn=lookup,dc=example,dc=org");
    assert!(settings.get_value(LOOKUP_BIND_PASSWORD) == "migration-fixture-password");
    assert_eq!(settings.get_value(USER_DN_SEARCH_BASE_DN), "ou=people,dc=example,dc=org");
    assert_eq!(settings.get_value(USER_DN_SEARCH_FILTER), "(uid=%s)");

    let incomplete = LegacyConfig { enabled: true, server_addr: "ldap.example.org:636".into(), ..Default::default() };
    set_identity_ldap(&mut server, incomplete);
    let settings = server.kv(config::IDENTITY_LDAP_SUB_SYS, config::DEFAULT);
    assert_eq!(settings.len(), 3);
    assert_eq!(settings.get_value(SERVER_ADDR), "ldap.example.org:636");
}
