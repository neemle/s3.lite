use super::super::dn_search::{dn_search_result_of, host_and_address};
use super::super::{
    CONNECTION_PARAM_MISCONFIGURED, CONNECTIVITY_ERROR, Config, Entry, EntryAttribute,
    GROUP_SEARCH_PARAMS_MISCONFIGURED, LOOKUP_BIND_ERROR, USER_DN_LOOKUP_ERROR, USER_SEARCH_PARAMS_MISCONFIGURED,
    decode_dn, normalize_dn,
};

fn configured_directory() -> Config {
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

#[test]
fn group_search_requires_a_base_and_a_membership_filter() {
    let mut config = configured_directory();
    config.group_search_filter = "(member=%d)".into();
    let validation = config.validate_offline();
    assert_eq!(validation.result, GROUP_SEARCH_PARAMS_MISCONFIGURED);
    assert_eq!(validation.detail, "Group Search Base DN is required.");

    config.group_search_base_dist_name = "ou=Teams,dc=example,dc=net".into();
    for (template, diagnostic) in [
        ("", "Group Search Filter is required"),
        ("(objectClass=groupOfNames)", "must contain at least one"),
        ("(&(member=%d)", "failed to compile"),
    ] {
        config.group_search_filter = template.into();
        let validation = config.validate_offline();
        assert_eq!(validation.result, GROUP_SEARCH_PARAMS_MISCONFIGURED);
        assert!(validation.detail.contains(diagnostic), "{}", validation.detail);
    }

    config.group_search_filter = "(memberUid=%s)".into();
    assert!(config.validate_offline().is_ok());
}

#[test]
fn invalid_host_formats_and_empty_lookup_users_are_reported_without_dialing() {
    let mut config = configured_directory();
    config.server_addr = "directory.example:636:bad".into();
    let validation = config.ensure_valid();
    assert_eq!(validation.result, CONNECTIVITY_ERROR);
    assert!(validation.error().contains("Could not connect"));
    assert_eq!(validation.to_string(), validation.error());
    let diagnostic = validation.format_error();
    assert!(diagnostic.contains("Suggestion: Check"));
    assert!(diagnostic.contains("Due to:"));

    let (lookup, validation) = config.validate_lookup("alice");
    assert!(lookup.is_none());
    assert_eq!(validation.result, CONNECTIVITY_ERROR);

    let (lookup, validation) = config.validate_lookup("");
    assert!(lookup.is_none());
    assert_eq!(validation.result, USER_DN_LOOKUP_ERROR);
    assert_eq!(validation.detail, "Provided username is empty");
    assert!(!validation.format_error().contains("Suggestion:"));

    assert_eq!(
        host_and_address("directory.example").unwrap(),
        ("directory.example".into(), "directory.example:636".into())
    );
    assert_eq!(
        host_and_address("[2001:db8::1]:389").unwrap(),
        ("2001:db8::1".into(), "[2001:db8::1]:389".into())
    );
}

#[test]
fn validation_reports_an_invalid_port_before_opening_a_socket() {
    let mut config = configured_directory();
    config.server_addr = "directory.example:ldap-service".into();

    let validation = config.ensure_valid();

    assert_eq!(validation.result, CONNECTIVITY_ERROR);
    assert!(validation.err_cause.unwrap().contains("invalid port"));
}

#[test]
fn srv_resolvers_reject_an_empty_domain_label_before_querying() {
    let explicit = super::DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
    for resolver in [None, Some(explicit)] {
        let mut config = Config {
            enabled: true,
            server_addr: "directory..example.".into(),
            srv_record_name: "ldap".into(),
            resolver,
            ..Default::default()
        };

        let validation = config.ensure_valid();

        assert_eq!(validation.result, CONNECTIVITY_ERROR);
        let error = validation.err_cause.unwrap();
        assert!(error.contains("DNS SRV Record lookup error"));
        assert!(error.contains("invalid domain name"));
    }
}

#[test]
fn ldap_config_applies_the_default_port_to_a_bracketed_ipv6_address() {
    let (host, dial_address) = host_and_address("[2001:db8::24]").unwrap();

    assert_eq!(host, "2001:db8::24");
    assert_eq!(dial_address, "[2001:db8::24]:636");
}

#[test]
fn decoded_dn_results_preserve_directory_attributes_and_the_actual_name() {
    let entry = Entry {
        dn: "UID=alice,DC=example,DC=net".into(),
        attributes: vec![EntryAttribute {
            name: "mail".into(),
            values: vec!["alice@example.net".into()],
            ..Default::default()
        }],
    };

    let result = dn_search_result_of(&entry).unwrap();
    assert_eq!(result.actual_dn, entry.dn);
    assert_eq!(result.norm_dn, "uid=alice,dc=example,dc=net");
    assert_eq!(result.attributes["mail"], ["alice@example.net"]);
    assert_eq!(result.parsed.to_string(), result.norm_dn);
    assert_eq!(normalize_dn(&entry.dn).unwrap(), result.norm_dn);
    assert!(
        normalize_dn("incomplete")
            .unwrap_err()
            .to_string()
            .contains("parse failure")
    );

    let invalid = Entry {
        dn: "incomplete".into(),
        ..Default::default()
    };
    assert!(
        dn_search_result_of(&invalid)
            .unwrap_err()
            .to_string()
            .contains("parse failure")
    );
}

#[test]
fn display_dn_decodes_escaped_names_and_reports_invalid_escape_bytes() {
    assert_eq!(
        decode_dn(r"  cn=\C3\89lodie\, Support  ").unwrap(),
        "cn=Élodie, Support"
    );
    assert_eq!(decode_dn(r"cn=Room\ ").unwrap(), "cn=Room ");
    assert_eq!(decode_dn(r"cn=\c3\a9lodie").unwrap(), "cn=\u{00e9}lodie");
    let bad_control_byte = decode_dn("cn=bad\\\n0").unwrap_err();
    assert!(bad_control_byte.to_string().contains("U+000A"));
    for input in [r"cn=bad\", r"cn=bad\A", r"cn=bad\é0", r"cn=bad\G0", r"cn=bad\0G"] {
        let error = decode_dn(input).unwrap_err();
        assert!(
            super::super::is_error_with_code(&error, super::super::LDAP_RESULT_INVALID_DN_SYNTAX),
            "{error}"
        );
    }
}
