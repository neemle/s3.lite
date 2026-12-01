use super::{Config, GROUP_SEARCH_PARAMS_MISCONFIGURED, USER_SEARCH_PARAMS_MISCONFIGURED};

fn directory_config() -> Config {
    Config {
        enabled: true,
        server_addr: "directory.example:636".into(),
        lookup_bind_dn: "cn=lookup,dc=example,dc=net".into(),
        user_dn_search_base_dist_name: "ou=Members,dc=example,dc=net".into(),
        user_dn_search_filter: "(uid=%s)".into(),
        ..Default::default()
    }
}

#[test]
fn duplicate_user_and_group_search_bases_are_rejected() {
    let mut users = directory_config();
    users.user_dn_search_base_dist_name = "ou=Members,dc=example,dc=net;OU=Members,DC=example,DC=net".into();
    let mut groups = directory_config();
    groups.group_search_base_dist_name = "ou=Teams,dc=example,dc=net;OU=Teams,DC=example,DC=net".into();
    groups.group_search_filter = "(member=%d)".into();

    for (mut config, expected) in [
        (users, USER_SEARCH_PARAMS_MISCONFIGURED),
        (groups, GROUP_SEARCH_PARAMS_MISCONFIGURED),
    ] {
        let validation = config.validate_offline();
        assert_eq!(validation.result, expected);
        assert!(validation.detail.contains("duplicates"), "{}", validation.detail);
    }
}
