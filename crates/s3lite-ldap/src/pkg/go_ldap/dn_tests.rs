use super::super::{
    LDAP_RESULT_INVALID_CREDENTIALS, LDAP_RESULT_NO_SUCH_OBJECT, escape_dn, escape_filter, get_ldap_error,
    is_error_any_of, is_error_with_code, ldap_result_code_map, new_error, parse_dn,
};

#[test]
fn distinguished_names_are_normalized_without_losing_escaped_values() {
    let dn = parse_dn(r"UID=awest+CN=Ana\, West,OU=People,DC=Example,DC=NET").unwrap();
    assert_eq!(dn.to_string(), r"cn=Ana\, West+uid=awest,ou=People,dc=Example,dc=NET");
    assert_eq!(dn.rd_ns[0].to_string(), r"cn=Ana\, West+uid=awest");
    assert_eq!(dn.rd_ns[0].attributes[1].to_string(), r"cn=Ana\, West");
    assert_eq!(dn.rd_ns[0].attributes[1].value, "Ana, West");

    let unicode = parse_dn(r"cn=Zo\C3\AB,ou=People,dc=Example,dc=NET").unwrap();
    assert_eq!(unicode.rd_ns[0].attributes[0].value, "Zoë");
    assert_eq!(unicode.to_string(), r"cn=Zo\c3\ab,ou=People,dc=Example,dc=NET");
    assert!(parse_dn(" \t").unwrap().rd_ns.is_empty());
    let empty_value = parse_dn("CN=,dc=example").unwrap();
    assert_eq!(empty_value.rd_ns[0].attributes[0].value, "");
}

#[test]
fn dn_comparison_keeps_rdn_order_and_applies_the_requested_case_rule() {
    let subject = parse_dn("cn=Anne+uid=alice,ou=People,dc=Example,dc=NET").unwrap();
    let reordered = parse_dn("UID=alice+CN=Anne,OU=People,DC=Example,DC=NET").unwrap();
    let case_changed = parse_dn("UID=Alice+CN=anne,OU=people,DC=example,DC=net").unwrap();
    let without_uid = parse_dn("cn=Anne,ou=People,dc=Example,dc=NET").unwrap();
    let different_uid = parse_dn("cn=Anne+uid=bob,ou=People,dc=Example,dc=NET").unwrap();
    let different_rdn_order = parse_dn("cn=Anne+uid=alice,ou=People,dc=NET,dc=Example").unwrap();

    assert!(subject.equal(&reordered));
    assert!(subject.equal_fold(&case_changed));
    assert!(!subject.equal(&case_changed));
    for different in [&without_uid, &different_uid, &different_rdn_order] {
        assert!(!subject.equal(different));
        assert!(!subject.equal_fold(different));
    }
    assert!(
        parse_dn("cn=Kleio,dc=example")
            .unwrap()
            .equal_fold(&parse_dn("cn=Kleio,DC=EXAMPLE").unwrap(),)
    );
    assert!(
        parse_dn("cn=Summer,dc=example")
            .unwrap()
            .equal_fold(&parse_dn("cn=ſummer,dc=example").unwrap(),)
    );
}

#[test]
fn ancestor_matching_checks_the_directory_suffix_and_requires_a_strict_parent() {
    let base = parse_dn("ou=People,dc=example,dc=net").unwrap();
    let child = parse_dn("uid=alice,ou=People,dc=example,dc=net").unwrap();
    let case_changed = parse_dn("uid=alice,ou=people,dc=EXAMPLE,dc=net").unwrap();
    let unrelated = parse_dn("uid=alice,ou=Devices,dc=example,dc=net").unwrap();

    assert!(base.ancestor_of(&child));
    assert!(base.ancestor_of_fold(&child));
    assert!(!base.ancestor_of(&case_changed));
    assert!(base.ancestor_of_fold(&case_changed));
    assert!(!base.ancestor_of(&unrelated));
    assert!(!base.ancestor_of_fold(&unrelated));
    assert!(!base.ancestor_of(&base));
    assert!(!child.ancestor_of_fold(&base));
    assert!(parse_dn("").unwrap().ancestor_of(&base));
}

#[test]
fn case_insensitive_dn_comparison_distinguishes_values_with_a_common_prefix() {
    let anne = parse_dn("CN=Anne,dc=example").unwrap();
    let ann = parse_dn("cn=ann,dc=example").unwrap();
    assert!(!anne.equal_fold(&ann));
    assert!(!anne.equal_fold(&parse_dn("cn=Anne,ou=People,dc=example").unwrap()));

    let street = parse_dn("cn=Stra\u{00df}e,dc=example").unwrap();
    let same_street = parse_dn("cn=STRA\u{1e9e}E,dc=example").unwrap();
    assert!(street.equal_fold(&same_street));
    let dotted = parse_dn("cn=\u{0130}pek,dc=example").unwrap();
    assert!(!dotted.equal_fold(&parse_dn("cn=Ipek,dc=example").unwrap()));

    let literal_equal_sign = parse_dn("cn=Room=West,dc=example").unwrap();
    assert_eq!(literal_equal_sign.rd_ns[0].attributes[0].value, "Room=West");
    assert_eq!(literal_equal_sign.to_string(), "cn=Room=West,dc=example");
}

#[test]
fn hexadecimal_ber_values_decode_to_their_directory_string() {
    let short = parse_dn("cn=#0c05416c696365,dc=example").unwrap();
    assert_eq!(short.to_string(), "cn=Alice,dc=example");

    let large = "Dir ".repeat(32);
    let hex = "44697220".repeat(32);
    let dn = parse_dn(&format!("description=#0c8180{hex},dc=example")).unwrap();
    assert_eq!(dn.rd_ns[0].attributes[0].value, large);
}

#[test]
fn distinguished_name_normalization_escapes_separator_and_padding_bytes() {
    let cases = [
        ("R\u{00e9}gion\\=Locale=Montr\u{00e9}al", r"r\c3\89gion\=locale=Montr\c3\a9al"),
        (r"cn=\#Meeting\ ,dc=example", r"cn=\#Meeting\ ,dc=example"),
        (r"cn=\ Meeting,dc=example", r"cn=\ Meeting,dc=example"),
        (r"cn=Path\\ ,dc=example", r"cn=Path\\,dc=example"),
    ];
    for (input, canonical) in cases {
        let dn = parse_dn(input).unwrap();
        assert_eq!(dn.to_string(), canonical);
        assert!(dn.equal(&parse_dn(canonical).unwrap()));
    }
}

#[test]
fn malformed_dn_assignments_and_ber_values_return_diagnostics() {
    for (dn, expected) in [
        ("uid,dc=example", "incomplete type, value pair"),
        ("uid=alice,dc", "ended with incomplete type, value pair"),
        (r"cn=unfinished\", "corrupted escaped character"),
        (r"cn=unfinished\A", "invalid byte"),
        ("cn=unfinished\\\u{00e9}0", "invalid byte"),
        (r"cn=invalid\G0", "invalid byte"),
        (r"cn=invalid\0G", "invalid byte"),
        (r"cn=invalid\0G,dc=example", "invalid byte"),
        (r"c\0G=invalid,dc=example", "invalid byte"),
        ("cn=invalid\\\n0", "U+000A"),
        ("cn=unescaped<mark", "unescaped character"),
        ("cn=unescaped\0mark", "unescaped NULL character"),
        ("cn=#0", "odd length hex string"),
        ("cn=#Z", "invalid byte"),
        ("cn=#0c", "unexpected EOF"),
        ("cn=#0c0541", "unexpected EOF"),
        ("cn=#0c810", "odd length hex string"),
        ("cn=#0c0G", "invalid byte"),
        ("cn=#0c81", "invalid length"),
        ("cn=#0c80", "invalid length"),
        ("cn=#0c85000000000141", "invalid length"),
        ("cn=#0c014142", "trailing bytes"),
    ] {
        let error = parse_dn(dn).unwrap_err();
        assert!(error.to_string().contains(expected), "{dn:?}: {error}");
    }
}

#[test]
fn dn_and_filter_escaping_preserve_literals_in_their_own_syntax() {
    let escaped = escape_dn(" #Ana, West+Bench ");
    assert_eq!(escaped, r"\ #Ana\, West\+Bench\ ");
    let parsed = parse_dn(&format!("cn={escaped}")).unwrap();
    assert_eq!(parsed.rd_ns[0].attributes[0].value, " #Ana, West+Bench ");

    assert_eq!(escape_dn("#archive"), r"\#archive");
    assert_eq!(escape_dn(""), "");
    assert_eq!(escape_dn("a\0b"), r"a\00b");
    assert_eq!(escape_filter("Zoë(Ops)*\\\0"), r"Zo\c3\ab\28Ops\29\2a\5c\00");
}

#[test]
fn ldap_status_codes_survive_an_error_context() {
    let failure =
        new_error(LDAP_RESULT_INVALID_CREDENTIALS, "directory bind rejected").context("could not look up account");
    let ldap_error = get_ldap_error(&failure).unwrap();
    assert_eq!(ldap_error.result_code, LDAP_RESULT_INVALID_CREDENTIALS);
    assert_eq!(ldap_error.unwrap(), Some("directory bind rejected"));
    assert!(ldap_error.to_string().contains("Invalid Credentials"));
    assert!(is_error_any_of(
        &failure,
        &[LDAP_RESULT_NO_SUCH_OBJECT, LDAP_RESULT_INVALID_CREDENTIALS]
    ));
    assert!(!is_error_with_code(&failure, LDAP_RESULT_NO_SUCH_OBJECT));
    assert!(!is_error_any_of(
        &anyhow::anyhow!("network down"),
        &[LDAP_RESULT_INVALID_CREDENTIALS]
    ));
    assert_eq!(ldap_result_code_map(LDAP_RESULT_NO_SUCH_OBJECT), Some("No Such Object"));
    assert_eq!(ldap_result_code_map(u16::MAX), None);
}
