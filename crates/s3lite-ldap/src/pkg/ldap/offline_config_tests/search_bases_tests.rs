use super::*;

#[test]
fn offline_validation_builds_search_bases_and_attribute_lists() {
    let mut config = configured_directory();
    config.user_dn_search_base_dist_name = "OU=Members,dc=example,dc=net; ;ou=Partners,dc=example,dc=net".into();
    config.user_dn_attributes = " displayName, , mail, employee-number ".into();
    config.group_search_base_dist_name = " OU=Teams,dc=example,dc=net ".into();
    config.group_search_filter = "(|(member=%d)(memberUid=%s))".into();

    let validation = config.validate_offline();
    assert!(validation.is_ok(), "{}", validation.format_error());
    assert_eq!(validation.error(), "");
    assert_eq!(validation.format_error(), "");
    let bases = config.get_user_dn_search_base_dist_names();
    assert_eq!(bases.len(), 2);
    assert_eq!(bases[0].original, "OU=Members,dc=example,dc=net");
    assert_eq!(bases[0].parsed.to_string(), "ou=Members,dc=example,dc=net");
    assert_eq!(bases[1].parsed.to_string(), "ou=Partners,dc=example,dc=net");
    assert!(bases.iter().all(|base| base.server_dn.is_empty()));
    assert_eq!(
        config.get_user_dn_attributes_list(),
        ["displayName", "mail", "employee-number"]
    );
    let groups = config.get_group_search_base_dist_names();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].parsed.to_string(), "ou=Teams,dc=example,dc=net");

    let original = config.duplicate();
    config.user_dn_attributes = "mail".into();
    assert!(config.validate_offline().is_ok());
    assert_eq!(
        original.get_user_dn_attributes_list(),
        ["displayName", "mail", "employee-number"]
    );
    assert_eq!(config.get_user_dn_attributes_list(), ["mail"]);
}

#[test]
fn invalid_connection_and_lookup_account_settings_return_specific_feedback() {
    let mut disabled = Config::default();
    let validation = disabled.validate_offline();
    assert!(validation.is_ok());
    assert_eq!(validation.detail, "Config is not enabled");
    assert_eq!(
        disabled.open_connection().unwrap_err().to_string(),
        "ldap is not configured"
    );

    let mut config = configured_directory();
    config.server_addr.clear();
    let validation = config.validate_offline();
    assert_eq!(validation.result, CONNECTION_PARAM_MISCONFIGURED);
    assert_eq!(validation.detail, "Address is empty");
    assert_eq!(validation.suggestion, "Set a server address.");

    config.server_addr = "directory.example".into();
    config.srv_record_name = "dns".into();
    let validation = config.validate_offline();
    assert_eq!(validation.result, CONNECTION_PARAM_MISCONFIGURED);
    assert_eq!(validation.detail, "SRV Record Name is invalid");
    assert!(
        config
            .open_connection()
            .unwrap_err()
            .to_string()
            .contains("invalid SRV")
    );

    config.srv_record_name.clear();
    config.lookup_bind_dn.clear();
    let validation = config.validate_offline();
    assert_eq!(validation.result, LOOKUP_BIND_ERROR);
    assert!(validation.suggestion.contains("LDAP service account"));
}

#[test]
fn malformed_search_bases_never_leave_stale_user_or_group_base_entries() {
    let mut config = configured_directory();
    config.group_search_base_dist_name = "ou=Teams,dc=example,dc=net".into();
    config.group_search_filter = "(member=%d)".into();
    assert!(config.validate_offline().is_ok());

    config.group_search_base_dist_name = "unassigned".into();
    let validation = config.validate_offline();
    assert_eq!(validation.result, GROUP_SEARCH_PARAMS_MISCONFIGURED);
    assert!(validation.detail.contains("unassigned"));
    assert!(config.get_group_search_base_dist_names().is_empty());

    config.user_dn_search_base_dist_name = "unassigned".into();
    let validation = config.validate_offline();
    assert_eq!(validation.result, USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(validation.detail.contains("unassigned"));
    assert!(config.get_user_dn_search_base_dist_names().is_empty());

    config.user_dn_search_base_dist_name = " ; ".into();
    let validation = config.validate_offline();
    assert_eq!(validation.result, USER_SEARCH_PARAMS_MISCONFIGURED);
    assert_eq!(validation.detail, "UserDN search base is empty");
}

#[test]
fn removing_group_search_configuration_clears_its_cached_bases() {
    let mut config = configured_directory();
    config.group_search_base_dist_name = "ou=Teams,dc=example,dc=net".into();
    config.group_search_filter = "(member=%d)".into();
    assert!(config.validate_offline().is_ok());
    assert_eq!(config.get_group_search_base_dist_names().len(), 1);

    config.group_search_base_dist_name.clear();
    config.group_search_filter.clear();
    assert!(config.validate_offline().is_ok());

    assert!(config.get_group_search_base_dist_names().is_empty());
}

#[test]
fn validation_names_the_ancestor_for_overlapping_search_bases_in_either_order() {
    let mut config = configured_directory();
    let parent = "ou=Teams,dc=example,dc=net";
    let child = "cn=Operations,ou=Teams,dc=example,dc=net";
    for bases in [format!("{parent};{child}"), format!("{child};{parent}")] {
        config.user_dn_search_base_dist_name = bases;
        let validation = config.validate_offline();
        assert_eq!(validation.result, USER_SEARCH_PARAMS_MISCONFIGURED);
        assert!(validation.detail.contains("is an ancestor of"));
        assert!(validation.detail.find(parent).unwrap() < validation.detail.find(child).unwrap());
    }

    config.user_dn_search_base_dist_name = "ou=Members,dc=example,dc=net".into();
    config.group_search_base_dist_name = format!("{child};{parent}");
    config.group_search_filter = "(member=%d)".into();
    let validation = config.validate_offline();
    assert_eq!(validation.result, GROUP_SEARCH_PARAMS_MISCONFIGURED);
    assert!(validation.detail.contains("is an ancestor of"));
}

#[test]
fn user_search_validation_checks_attributes_and_the_filter_template() {
    let mut config = configured_directory();
    config.user_dn_attributes = "displayName,1.1".into();
    let validation = config.validate_offline();
    assert_eq!(validation.result, USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(validation.detail.contains("attribute name"));
    assert!(validation.detail.contains("1.1"));

    config.user_dn_attributes.clear();
    for (template, diagnostic) in [
        ("", "search filter is empty"),
        ("(uniqueMember=%d)", "contains"),
        ("(objectClass=person)", "does not contain"),
        ("(&(uid=%s)", "failed to compile"),
    ] {
        config.user_dn_search_filter = template.into();
        let validation = config.validate_offline();
        assert_eq!(validation.result, USER_SEARCH_PARAMS_MISCONFIGURED);
        assert!(validation.detail.contains(diagnostic), "{}", validation.detail);
        assert!(!validation.suggestion.is_empty());
    }
}

#[test]
fn invalid_user_attributes_clear_the_previous_attribute_selection() {
    let mut config = configured_directory();
    config.user_dn_attributes = "mail".into();
    assert!(config.validate_offline().is_ok());
    assert_eq!(config.get_user_dn_attributes_list(), ["mail"]);

    config.user_dn_attributes = "displayName,1.1".into();
    let validation = config.validate_offline();

    assert_eq!(validation.result, USER_SEARCH_PARAMS_MISCONFIGURED);
    assert!(validation.detail.contains("attribute name `1.1` is invalid"));
    assert!(config.get_user_dn_attributes_list().is_empty());
}
