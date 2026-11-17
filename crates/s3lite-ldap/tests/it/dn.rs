//! DN parsing, comparison and escaping (RFC 4514 / 4515), the entry/search value types and the error helpers of
//! `go_ldap` and `ldap`.
use crate::codes::NAMES;
use s3lite_ldap::pkg::go_ldap as g;
use s3lite_ldap::pkg::ldap;

fn parse(s: &str) -> g::DN {
    g::ParseDN(s).unwrap_or_else(|e| panic!("ParseDN({:?}) failed: {}", s, e))
}

fn err(s: &str) -> String {
    g::ParseDN(s).expect_err(s).to_string()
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
        assert_eq!(dn.String(), want, "String() of {:?}", input);
        assert_eq!(dn.to_string(), want, "Display of {:?}", input);
        assert_eq!(dn.RDNs.len(), rdns, "RDN count of {:?}", input);
    }
}

#[test]
fn parse_dn_structure() {
    let dn = parse("cn=Jo\\, Doe+sn=Doe,dc=example");
    assert_eq!(dn.RDNs.len(), 2);
    let first = &dn.RDNs[0];
    assert_eq!(first.Attributes.len(), 2);
    assert_eq!((first.Attributes[0].Type.as_str(), first.Attributes[0].Value.as_str()), ("cn", "Jo, Doe"));
    assert_eq!((first.Attributes[1].Type.as_str(), first.Attributes[1].Value.as_str()), ("sn", "Doe"));
    assert_eq!(first.Attributes[0].to_string(), "cn=Jo\\, Doe");
    assert_eq!(first.to_string(), "cn=Jo\\, Doe+sn=Doe");
    assert!(parse("").RDNs.is_empty());
    assert!(parse("   ").RDNs.is_empty());
    // a BER encoded value: OCTET STRING "Hi"
    assert_eq!(parse("cn=#04024869").RDNs[0].Attributes[0].Value, "Hi");
    // the long length form
    assert_eq!(parse("cn=#04810141").RDNs[0].Attributes[0].Value, "A");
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
    let a = parse("CN=Bob,DC=Example");
    let b = parse("cn=Bob,dc=Example");
    let c = parse("cn=bob,dc=example");
    assert!(a.Equal(&b), "attribute types compare case-insensitively");
    assert!(!a.Equal(&c), "values compare exactly");
    assert!(a.EqualFold(&c), "EqualFold ignores the case of values too");
    assert!(!a.Equal(&parse("dc=Example")), "different RDN counts");
    assert!(!a.EqualFold(&parse("dc=Example")));
    assert!(!a.EqualFold(&parse("cn=Bob,dc=Other")));

    // multi-valued RDNs: the order of the attributes does not matter
    assert!(parse("cn=a+sn=b,dc=x").Equal(&parse("sn=b+cn=a,dc=x")));
    assert!(parse("cn=a+sn=b,dc=x").EqualFold(&parse("SN=B+CN=A,dc=x")));
    assert!(!parse("cn=a+sn=b").Equal(&parse("cn=a+sn=c")));
    assert!(!parse("cn=a+sn=b").Equal(&parse("cn=a")), "different attribute counts");
    assert!(!parse("cn=a+sn=b").EqualFold(&parse("cn=a")));
    assert!(!parse("cn=a+sn=b").EqualFold(&parse("cn=a+sn=c")));

    let root = parse("dc=x");
    let leaf = parse("cn=a,ou=u,dc=x");
    assert!(root.AncestorOf(&leaf));
    assert!(parse("ou=u,dc=x").AncestorOf(&leaf));
    assert!(!leaf.AncestorOf(&root));
    assert!(!root.AncestorOf(&root), "a DN is not its own ancestor");
    assert!(!parse("dc=y").AncestorOf(&leaf));
    assert!(parse("DC=X").AncestorOfFold(&leaf));
    assert!(!parse("DC=X").AncestorOf(&leaf), "values compare exactly in AncestorOf");
    assert!(!leaf.AncestorOfFold(&root));
    assert!(!parse("dc=y").AncestorOfFold(&leaf));
}

#[test]
fn attribute_equality_folds_unicode() {
    let atv = |t: &str, v: &str| g::AttributeTypeAndValue { Type: t.to_string(), Value: v.to_string() };
    assert!(atv("k", "1").Equal(&atv("\u{212a}", "1")), "KELVIN SIGN folds to k");
    assert!(atv("s", "1").Equal(&atv("\u{17f}", "1")), "LONG S folds to s");
    assert!(atv("cn", "\u{c9}").EqualFold(&atv("CN", "\u{e9}")));
    assert!(!atv("cn", "\u{c9}").Equal(&atv("cn", "\u{e9}")));
    assert!(!atv("cn", "a").EqualFold(&atv("cn", "ab")), "different lengths");
    assert!(!atv("cn", "ab").EqualFold(&atv("cn", "a")));
    assert!(!atv("cn", "x").EqualFold(&atv("cn", "\u{130}")), "multi-char case mappings do not fold");
    assert!(!atv("cn", "\u{df}").EqualFold(&atv("cn", "x")));
    // the same folding is used when a type is written out
    assert_eq!(atv("\u{c9}", "v").String(), atv("\u{e9}", "v").String());
}

#[test]
fn attribute_values_are_escaped_when_written() {
    let atv = |t: &str, v: &str| g::AttributeTypeAndValue { Type: t.to_string(), Value: v.to_string() }.String();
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
    assert_eq!(g::EscapeDN(""), "");
    assert_eq!(g::EscapeDN("plain"), "plain");
    assert_eq!(g::EscapeDN(" a "), "\\ a\\ ");
    assert_eq!(g::EscapeDN(" "), "\\ ");
    assert_eq!(g::EscapeDN("#a#"), "\\#a#");
    assert_eq!(g::EscapeDN("a\"+,;<>\\b"), "a\\\"\\+\\,\\;\\<\\>\\\\b");
    assert_eq!(g::EscapeDN("a\0b"), "a\\00b");
    assert_eq!(g::EscapeDN("caf\u{e9}"), "caf\u{e9}");

    assert_eq!(g::EscapeFilter(""), "");
    assert_eq!(g::EscapeFilter("a(b)c*d\\e"), "a\\28b\\29c\\2ad\\5ce");
    assert_eq!(g::EscapeFilter("a\0b"), "a\\00b");
    assert_eq!(g::EscapeFilter("caf\u{e9}"), "caf\\c3\\a9");
    assert_eq!(g::EscapeFilter("\u{20ac}"), "\\e2\\82\\ac");
}

#[test]
fn escaped_filter_text_survives_the_compiler() {
    // EscapeFilter output must always be accepted by CompileFilter and decode back to the original bytes
    for raw in ["a(b)", "x*y", "back\\slash", "caf\u{e9}", "\0nul", "plain"] {
        let f = format!("(cn={})", g::EscapeFilter(raw));
        let packet = g::CompileFilter(&f).unwrap_or_else(|e| panic!("{}: {}", f, e));
        let (top, _) = crate::ber::parse(&packet).unwrap();
        assert_eq!(top.tag, 0xa3);
        assert_eq!(top.kids()[1].content, raw.as_bytes(), "{}", f);
    }
}

#[test]
fn normalize_and_decode_dn() {
    assert_eq!(ldap::NormalizeDN("CN=Bob , DC=Example").unwrap(), "cn=Bob,dc=Example");
    assert_eq!(ldap::NormalizeDN("").unwrap(), "");
    let e = ldap::NormalizeDN("cn").unwrap_err().to_string();
    assert_eq!(e, "DN (cn) parse failure: DN ended with incomplete type, value pair");

    assert_eq!(ldap::DecodeDN("cn=Jo\\, Doe\\41").unwrap(), "cn=Jo, DoeA");
    assert_eq!(ldap::DecodeDN("  cn=x  ").unwrap(), "cn=x");
    assert_eq!(ldap::DecodeDN("cn=x\\ ").unwrap(), "cn=x ", "an escaped trailing space is kept");
    assert_eq!(ldap::DecodeDN("\u{e9}").unwrap(), "\u{e9}");
    let cases = [
        ("cn=a\\", "LDAP Result Code 34 \"Invalid DN Syntax\": got corrupted escaped character: 'cn=a\\'"),
        ("cn=\\z", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: encoding/hex: invalid byte: z"),
        ("\\zz", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: encoding/hex: invalid byte: U+007A 'z'"),
        ("\\1z", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: encoding/hex: invalid byte: U+007A 'z'"),
        ("\\1\u{1}", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: encoding/hex: invalid byte: U+0001"),
        ("\\\u{e9}x", "LDAP Result Code 34 \"Invalid DN Syntax\": unable to decode escaped character: invalid byte: \u{e9}x"),
    ];
    for (input, want) in cases {
        let e = ldap::DecodeDN(input).expect_err(input);
        assert_eq!(e.to_string(), want, "DecodeDN({:?})", input);
        assert!(g::IsErrorWithCode(&e, g::LDAPResultInvalidDNSyntax));
    }
}

#[test]
fn result_code_names_are_complete() {
    let mut seen = Vec::new();
    for code in 0..=u16::MAX {
        if let Some(name) = g::LDAPResultCodeMap(code) {
            seen.push((code, name));
        }
    }
    let mut want = NAMES.to_vec();
    want.sort();
    assert_eq!(seen, want, "exactly the named codes");
    // codes without a name
    for code in [9, 15, 60, 61, 70, 76, 117, 207, 5000] {
        assert_eq!(g::LDAPResultCodeMap(code), None, "{}", code);
    }
}

#[test]
fn ldap_errors() {
    let e = g::NewError(g::LDAPResultInvalidCredentials, "bad password");
    assert_eq!(e.to_string(), "LDAP Result Code 49 \"Invalid Credentials\": bad password");
    let inner = g::GetLDAPError(&e).expect("an ldap::Error inside");
    assert_eq!(inner.ResultCode, 49);
    assert_eq!(inner.Unwrap(), Some("bad password"));
    assert_eq!(inner.MatchedDN, "");
    assert!(g::IsErrorWithCode(&e, 49));
    assert!(!g::IsErrorWithCode(&e, 32));
    assert!(g::IsErrorAnyOf(&e, &[32, 49]));
    assert!(!g::IsErrorAnyOf(&e, &[]));
    assert!(!g::IsErrorAnyOf(&e, &[1, 2]));

    let plain = anyhow::anyhow!("not an ldap error");
    assert!(g::GetLDAPError(&plain).is_none());
    assert!(!g::IsErrorWithCode(&plain, 49));
    assert!(!g::IsErrorAnyOf(&plain, &[49]));

    let bare = g::Error { Err: None, ResultCode: 32, MatchedDN: "dc=x".into() };
    assert_eq!(bare.to_string(), "LDAP Result Code 32 \"No Such Object\"");
    assert_eq!(bare.Unwrap(), None);
    let unknown = g::Error { Err: Some("x".into()), ResultCode: 999, MatchedDN: String::new() };
    assert_eq!(unknown.to_string(), "LDAP Result Code 999 \"\": x");
    assert_eq!(g::Error::default().ResultCode, 0);
}

#[test]
fn entry_accessors() {
    let e = g::Entry {
        DN: "uid=a,dc=x".into(),
        Attributes: vec![
            g::EntryAttribute { Name: "cn".into(), Values: vec!["A".into(), "B".into()], ByteValues: vec![b"A".to_vec(), b"B".to_vec()] },
            g::EntryAttribute { Name: "Mail".into(), Values: vec!["a@x".into()], ByteValues: vec![b"a@x".to_vec()] },
        ],
    };
    assert_eq!(e.GetAttributeValues("cn"), vec!["A", "B"]);
    assert_eq!(e.GetAttributeValue("cn"), "A");
    assert_eq!(e.GetAttributeValues("CN"), Vec::<String>::new(), "exact name match");
    assert_eq!(e.GetAttributeValue("missing"), "");
    assert_eq!(e.GetEqualFoldAttributeValues("MAIL"), vec!["a@x"]);
    assert_eq!(e.GetEqualFoldAttributeValue("mail"), "a@x");
    assert_eq!(e.GetEqualFoldAttributeValues("nope"), Vec::<String>::new());
    assert_eq!(e.GetEqualFoldAttributeValue("nope"), "");
    assert_eq!(e.GetRawAttributeValues("cn"), vec![b"A".to_vec(), b"B".to_vec()]);
    assert!(e.GetRawAttributeValues("CN").is_empty());
    assert_eq!(e.GetEqualFoldRawAttributeValues("MAIL"), vec![b"a@x".to_vec()]);
    assert!(e.GetEqualFoldRawAttributeValues("nope").is_empty());
    assert_eq!(e.Attributes[0].PrettyPrint(2), "cn: [\"A\", \"B\"]");
    assert_eq!(e.PrettyPrint(2), "  DN: uid=a,dc=x\n  cn: [\"A\", \"B\"]\n  Mail: [\"a@x\"]\n");
    assert_eq!(g::Entry::default().PrettyPrint(0), "DN: \n");
}

struct Marker;
impl g::Control for Marker {
    fn GetControlType(&self) -> String {
        "1.2.3".into()
    }
}

#[test]
fn search_request_construction() {
    let r = g::SearchRequest {
        BaseDN: "dc=x".into(),
        Scope: g::ScopeSingleLevel,
        DerefAliases: g::DerefAlways,
        SizeLimit: 5,
        TimeLimit: 6,
        TypesOnly: true,
        Filter: "(a=b)".into(),
        Attributes: vec!["cn".into()],
        ..Default::default()
    };
    assert_eq!((r.BaseDN.as_str(), r.Scope, r.DerefAliases, r.SizeLimit, r.TimeLimit, r.TypesOnly), ("dc=x", 1, 3, 5, 6, true));
    assert_eq!(r.Filter, "(a=b)");
    assert_eq!(r.Attributes, vec!["cn"]);
    assert!(r.Controls.is_empty());
    let ctl: Vec<Box<dyn g::Control>> = vec![Box::new(g::ControlString { ControlType: "1.2.3.4".into(), Criticality: true, ControlValue: "v".into() }), Box::new(Marker)];
    let r = g::SearchRequest { Filter: "(a=b)".into(), Controls: ctl, ..Default::default() };
    assert_eq!(r.Controls.len(), 2);
    assert_eq!(r.Controls[0].GetControlType(), "1.2.3.4");
    assert!(r.Controls[0].as_control_string().is_some());
    assert_eq!(r.Controls[1].GetControlType(), "1.2.3");
    assert!(r.Controls[1].as_control_string().is_none(), "only ControlString can be sent");
    assert_eq!(g::SearchRequest::default().Scope, g::ScopeBaseObject);
    assert_eq!([g::ScopeBaseObject, g::ScopeSingleLevel, g::ScopeWholeSubtree], [0, 1, 2]);
    assert_eq!([g::NeverDerefAliases, g::DerefInSearching, g::DerefFindingBaseObj, g::DerefAlways], [0, 1, 2, 3]);
}
