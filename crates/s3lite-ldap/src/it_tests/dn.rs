//! DN parsing, comparison and escaping (RFC 4514 / 4515), the entry/search value types and the error helpers of
//! `go_ldap` and `ldap`.
use crate::it_tests::codes::NAMES;
use crate::pkg::go_ldap;
use crate::pkg::ldap;

fn parse(text: &str) -> go_ldap::DN {
    go_ldap::parse_dn(text).unwrap_or_else(|error| panic!("ParseDN({:?}) failed: {}", text, error))
}

fn err(text: &str) -> String {
    go_ldap::parse_dn(text).expect_err(text).to_string()
}

#[test]
fn parse_dn_normalises_through_string() {
    let cases = [
        ("cn=Jo\\, Doe,ou=People,dc=example,dc=org", "cn=Jo\\, Doe,ou=People,dc=example,dc=org", 4),
        ("CN=Bob,DC=Example", "cn=Bob,dc=Example", 2),
        ("uid=a+cn=b,dc=x", "cn=b+uid=a,dc=x", 2),
        ("cn = x , dc=y", "cn=x,dc=y", 2),
        ("cn=x\\ ,dc=y", "cn=x\\ ,dc=y", 2),
        ("cn=\\#abc", "cn=\\#abc", 1),
        ("cn=a=b", "cn=a=b", 1),
        ("a\\=b=v", "a\\=b=v", 1),
        ("cn=a;dc=b", "cn=a,dc=b", 2),
        ("cn=\u{e9}", "cn=\\c3\\a9", 1),
        ("cn=a\\0ab", "cn=a\\0ab", 1),
        ("cn=a\\\"b\\+c\\;d\\<e\\>f\\\\g", "cn=a\\\"b\\+c\\;d\\<e\\>f\\\\g", 1),
        ("cn=\\41\\62", "cn=Ab", 1),
    ];
    for (input, want, rdns) in cases {
        let dn = parse(input);
        assert_eq!(dn.string(), want, "String() of {:?}", input);
        assert_eq!(dn.to_string(), want, "Display of {:?}", input);
        assert_eq!(dn.rd_ns.len(), rdns, "RDN count of {:?}", input);
    }
}

#[test]
fn parse_dn_structure() {
    let dn = parse("cn=Jo\\, Doe+sn=Doe,dc=example");
    assert_eq!(dn.rd_ns.len(), 2);
    let first = &dn.rd_ns[0];
    assert_eq!(first.attributes.len(), 2);
    assert_eq!((first.attributes[0].type_.as_str(), first.attributes[0].value.as_str()), ("cn", "Jo, Doe"));
    assert_eq!((first.attributes[1].type_.as_str(), first.attributes[1].value.as_str()), ("sn", "Doe"));
    assert_eq!(first.attributes[0].to_string(), "cn=Jo\\, Doe");
    assert_eq!(first.to_string(), "cn=Jo\\, Doe+sn=Doe");
    assert!(parse("").rd_ns.is_empty());
    assert!(parse("   ").rd_ns.is_empty());
    // a BER encoded value: OCTET STRING "Hi"
    assert_eq!(parse("cn=#04024869").rd_ns[0].attributes[0].value, "Hi");
    // the long length form
    assert_eq!(parse("cn=#04810141").rd_ns[0].attributes[0].value, "A");
}

#[test]
fn parse_dn_errors() {
    let cases = [
        ("cn", "DN ended with incomplete type, value pair"),
        ("cn=a,", "DN ended with incomplete type, value pair"),
        (",cn=a", "incomplete type, value pair"),
        ("cn=a+,b=c", "incomplete type, value pair"),
        ("cn=a\"b", "got unescaped character: '\"'"),
        ("cn=a<b", "got unescaped character: '<'"),
        ("cn=a>b", "got unescaped character: '>'"),
        ("cn=a\0b", "got unescaped NULL character"),
        ("cn=a\\", "got corrupted escaped character: 'a\\'"),
        ("cn=\\z", "failed to decode escaped character: encoding/hex: invalid byte: z"),
        ("cn=\\zz", "failed to decode escaped character: encoding/hex: invalid byte: U+007A 'z'"),
        ("cn=\\1z", "failed to decode escaped character: encoding/hex: invalid byte: U+007A 'z'"),
        ("cn=\\\u{e9}x", "failed to decode escaped character: invalid byte: \u{e9}x"),
        ("cn=\\\u{1}x\u{1}", "failed to decode escaped character: encoding/hex: invalid byte: U+0001"),
    ];
    for (input, want) in cases {
        assert_eq!(err(input), want, "ParseDN({:?})", input);
    }
    // an error in the type is reported too
    assert_eq!(err("c\"n=a"), "got unescaped character: '\"'");
}

#[test]
fn parse_dn_ber_value_errors() {
    let pre = "failed to decode BER encoding: ";
    let cases = [
        ("cn=#0", "encoding/hex: odd length hex string"),
        ("cn=#z", "encoding/hex: invalid byte: U+007A 'z'"),
        ("cn=#zz", "encoding/hex: invalid byte: U+007A 'z'"),
        ("cn=#0z", "encoding/hex: invalid byte: U+007A 'z'"),
        ("cn=#", "unexpected EOF"),
        ("cn=#04", "unexpected EOF"),
        ("cn=#0405", "unexpected EOF"),
        ("cn=#0480", "invalid length"),
        ("cn=#048501", "invalid length"),
        ("cn=#0482ff", "invalid length"),
        ("cn=#04014142", "trailing bytes after value"),
    ];
    for (input, want) in cases {
        assert_eq!(err(input), format!("{}{}", pre, want), "ParseDN({:?})", input);
    }
}

#[test]
fn dn_equality_and_ancestry() {
    let upper_types = parse("CN=Bob,DC=Example");
    let lower_types = parse("cn=Bob,dc=Example");
    let lower_values = parse("cn=bob,dc=example");
    assert!(upper_types.equal(&lower_types), "attribute types compare case-insensitively");
    assert!(!upper_types.equal(&lower_values), "values compare exactly");
    assert!(upper_types.equal_fold(&lower_values), "EqualFold ignores the case of values too");
    assert!(!upper_types.equal(&parse("dc=Example")), "different RDN counts");
    assert!(!upper_types.equal_fold(&parse("dc=Example")));
    assert!(!upper_types.equal_fold(&parse("cn=Bob,dc=Other")));

    // multi-valued RDNs: the order of the attributes does not matter
    assert!(parse("cn=a+sn=b,dc=x").equal(&parse("sn=b+cn=a,dc=x")));
    assert!(parse("cn=a+sn=b,dc=x").equal_fold(&parse("SN=B+CN=A,dc=x")));
    assert!(!parse("cn=a+sn=b").equal(&parse("cn=a+sn=c")));
    assert!(!parse("cn=a+sn=b").equal(&parse("cn=a")), "different attribute counts");
    assert!(!parse("cn=a+sn=b").equal_fold(&parse("cn=a")));
    assert!(!parse("cn=a+sn=b").equal_fold(&parse("cn=a+sn=c")));

    let root = parse("dc=x");
    let leaf = parse("cn=a,ou=u,dc=x");
    assert!(root.ancestor_of(&leaf));
    assert!(parse("ou=u,dc=x").ancestor_of(&leaf));
    assert!(!leaf.ancestor_of(&root));
    assert!(!root.ancestor_of(&root), "a DN is not its own ancestor");
    assert!(!parse("dc=y").ancestor_of(&leaf));
    assert!(parse("DC=X").ancestor_of_fold(&leaf));
    assert!(!parse("DC=X").ancestor_of(&leaf), "values compare exactly in AncestorOf");
    assert!(!leaf.ancestor_of_fold(&root));
    assert!(!parse("dc=y").ancestor_of_fold(&leaf));
}

#[test]
fn attribute_equality_folds_unicode() {
    let atv = |attr_type: &str, attr_value: &str| go_ldap::AttributeTypeAndValue { type_: attr_type.to_string(), value: attr_value.to_string() };
    assert!(atv("k", "1").equal(&atv("\u{212a}", "1")), "KELVIN SIGN folds to k");
    assert!(atv("s", "1").equal(&atv("\u{17f}", "1")), "LONG S folds to s");
    assert!(atv("cn", "\u{c9}").equal_fold(&atv("CN", "\u{e9}")));
    assert!(!atv("cn", "\u{c9}").equal(&atv("cn", "\u{e9}")));
    assert!(!atv("cn", "a").equal_fold(&atv("cn", "ab")), "different lengths");
    assert!(!atv("cn", "ab").equal_fold(&atv("cn", "a")));
    assert!(!atv("cn", "x").equal_fold(&atv("cn", "\u{130}")), "multi-char case mappings do not fold");
    assert!(!atv("cn", "\u{df}").equal_fold(&atv("cn", "x")));
    // the same folding is used when a type is written out
    assert_eq!(atv("\u{c9}", "v").string(), atv("\u{e9}", "v").string());
}

#[test]
fn attribute_values_are_escaped_when_written() {
    let atv = |attr_type: &str, attr_value: &str| go_ldap::AttributeTypeAndValue { type_: attr_type.to_string(), value: attr_value.to_string() }.string();
    assert_eq!(atv("cn", " lead"), "cn=\\ lead");
    assert_eq!(atv("cn", "trail "), "cn=trail\\ ");
    assert_eq!(atv("cn", "#hash"), "cn=\\#hash");
    assert_eq!(atv("cn", "a,b+c"), "cn=a\\,b\\+c");
    assert_eq!(atv("cn", "a\u{1}b\u{7f}"), "cn=a\\01b\\7f");
    assert_eq!(atv("c=n", "v"), "c\\=n=v", "'=' is only escaped inside the type");
    assert_eq!(atv("cn", ""), "cn=");
}

#[test]
fn escape_dn_and_filter() {
    assert_eq!(go_ldap::escape_dn(""), "");
    assert_eq!(go_ldap::escape_dn("plain"), "plain");
    assert_eq!(go_ldap::escape_dn(" a "), "\\ a\\ ");
    assert_eq!(go_ldap::escape_dn(" "), "\\ ");
    assert_eq!(go_ldap::escape_dn("#a#"), "\\#a#");
    assert_eq!(go_ldap::escape_dn("a\"+,;<>\\b"), "a\\\"\\+\\,\\;\\<\\>\\\\b");
    assert_eq!(go_ldap::escape_dn("a\0b"), "a\\00b");
    assert_eq!(go_ldap::escape_dn("caf\u{e9}"), "caf\u{e9}");

    assert_eq!(go_ldap::escape_filter(""), "");
    assert_eq!(go_ldap::escape_filter("a(b)c*d\\e"), "a\\28b\\29c\\2ad\\5ce");
    assert_eq!(go_ldap::escape_filter("a\0b"), "a\\00b");
    assert_eq!(go_ldap::escape_filter("caf\u{e9}"), "caf\\c3\\a9");
    assert_eq!(go_ldap::escape_filter("\u{20ac}"), "\\e2\\82\\ac");
}

#[test]
fn escaped_filter_text_survives_the_compiler() {
    // EscapeFilter output must always be accepted by CompileFilter and decode back to the original bytes
    for raw in ["a(b)", "x*y", "back\\slash", "caf\u{e9}", "\0nul", "plain"] {
        let f = format!("(cn={})", go_ldap::escape_filter(raw));
        let packet = go_ldap::compile_filter(&f).unwrap_or_else(|error| panic!("{}: {}", f, error));
        let (top, _) = crate::it_tests::ber::parse(&packet).unwrap();
        assert_eq!(top.tag, 0xa3);
        assert_eq!(top.kids()[1].content, raw.as_bytes(), "{}", f);
    }
}

#[test]
fn normalize_and_decode_dn() {
    assert_eq!(ldap::normalize_dn("CN=Bob , DC=Example").unwrap(), "cn=Bob,dc=Example");
    assert_eq!(ldap::normalize_dn("").unwrap(), "");
    let error = ldap::normalize_dn("cn").unwrap_err().to_string();
    assert_eq!(error, "DN (cn) parse failure: DN ended with incomplete type, value pair");

    assert_eq!(ldap::decode_dn("cn=Jo\\, Doe\\41").unwrap(), "cn=Jo, DoeA");
    assert_eq!(ldap::decode_dn("  cn=x  ").unwrap(), "cn=x");
    assert_eq!(ldap::decode_dn("cn=x\\ ").unwrap(), "cn=x ", "an escaped trailing space is kept");
    assert_eq!(ldap::decode_dn("\u{e9}").unwrap(), "\u{e9}");
    let cases = [
        ("cn=a\\", "LDAP Result Code 34 \"Invalid DN Syntax\": got corrupted escaped character: 'cn=a\\'"),
        ("cn=\\z", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: encoding/hex: invalid byte: z"),
        ("\\zz", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: encoding/hex: invalid byte: U+007A 'z'"),
        ("\\1z", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: encoding/hex: invalid byte: U+007A 'z'"),
        ("\\1\u{1}", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: encoding/hex: invalid byte: U+0001"),
        ("\\\u{e9}x", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: invalid byte: \u{e9}x"),
    ];
    for (input, want) in cases {
        let error = ldap::decode_dn(input).expect_err(input);
        assert_eq!(error.to_string(), want, "DecodeDN({:?})", input);
        assert!(go_ldap::is_error_with_code(&error, go_ldap::LDAP_RESULT_INVALID_DN_SYNTAX));
    }
}

#[test]
fn result_code_names_are_complete() {
    let mut seen = Vec::new();
    for code in 0..=u16::MAX {
        if let Some(name) = go_ldap::ldap_result_code_map(code) {
            seen.push((code, name));
        }
    }
    let mut want = NAMES.to_vec();
    want.sort();
    assert_eq!(seen, want, "exactly the named codes");
    // codes without a name
    for code in [9, 15, 60, 61, 70, 76, 117, 207, 5000] {
        assert_eq!(go_ldap::ldap_result_code_map(code), None, "{}", code);
    }
}

#[test]
fn ldap_errors() {
    let error = go_ldap::new_error(go_ldap::LDAP_RESULT_INVALID_CREDENTIALS, "bad password");
    assert_eq!(error.to_string(), "LDAP Result Code 49 \"Invalid Credentials\": bad password");
    let inner = go_ldap::get_ldap_error(&error).expect("an ldap::Error inside");
    assert_eq!(inner.result_code, 49);
    assert_eq!(inner.unwrap(), Some("bad password"));
    assert_eq!(inner.matched_dn, "");
    assert!(go_ldap::is_error_with_code(&error, 49));
    assert!(!go_ldap::is_error_with_code(&error, 32));
    assert!(go_ldap::is_error_any_of(&error, &[32, 49]));
    assert!(!go_ldap::is_error_any_of(&error, &[]));
    assert!(!go_ldap::is_error_any_of(&error, &[1, 2]));

    let plain = anyhow::anyhow!("not an ldap error");
    assert!(go_ldap::get_ldap_error(&plain).is_none());
    assert!(!go_ldap::is_error_with_code(&plain, 49));
    assert!(!go_ldap::is_error_any_of(&plain, &[49]));

    let bare = go_ldap::Error { err: None, result_code: 32, matched_dn: "dc=x".into() };
    assert_eq!(bare.to_string(), "LDAP Result Code 32 \"No Such Object\"");
    assert_eq!(bare.unwrap(), None);
    let unknown = go_ldap::Error { err: Some("x".into()), result_code: 999, matched_dn: String::new() };
    assert_eq!(unknown.to_string(), "LDAP Result Code 999 \"\": x");
    assert_eq!(go_ldap::Error::default().result_code, 0);
}

