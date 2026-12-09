use super::*;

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
    let explicit = super::super::DnsConf::parse("nameserver 192.0.2.53\noptions attempts:1", "worker");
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
            super::super::super::is_error_with_code(&error, super::super::super::LDAP_RESULT_INVALID_DN_SYNTAX),
            "{error}"
        );
    }
}
