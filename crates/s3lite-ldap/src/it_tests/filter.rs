//! `CompileFilter`: RFC 4515 string filters to the RFC 4511 BER `Filter`, checked against bytes built by the
//! independent codec of `ber.rs`.
use crate::it_tests::ber::{cat, oct, tlv};
use crate::pkg::go_ldap;

fn pair(tag: u8, attribute: &str, value: &str) -> Vec<u8> {
    tlv(tag, &cat(&[oct(0x04, attribute.as_bytes()), oct(0x04, value.as_bytes())]))
}

fn eq(attribute: &str, value: &str) -> Vec<u8> {
    pair(0xa3, attribute, value)
}

fn substr(attribute: &str, parts: &[(u8, &str)]) -> Vec<u8> {
    let seq = tlv(0x30, &cat(&parts.iter().map(|(part_tag, part_text)| oct(*part_tag, part_text.as_bytes())).collect::<Vec<_>>()));
    tlv(0xa4, &cat(&[oct(0x04, attribute.as_bytes()), seq]))
}

fn ext(rule: &str, attribute: &str, match_value: &str, dn: bool) -> Vec<u8> {
    let mut kids = Vec::new();
    if !rule.is_empty() {
        kids.push(oct(0x81, rule.as_bytes()));
    }
    if !attribute.is_empty() {
        kids.push(oct(0x82, attribute.as_bytes()));
    }
    kids.push(oct(0x83, match_value.as_bytes()));
    if dn {
        kids.push(tlv(0x84, &[0xff]));
    }
    tlv(0xa9, &cat(&kids))
}

fn compile(f: &str) -> Vec<u8> {
    go_ldap::compile_filter(f).unwrap_or_else(|error| panic!("CompileFilter({:?}): {}", f, error))
}

#[test]
fn simple_items() {
    assert_eq!(compile("(cn=foo)"), eq("cn", "foo"));
    assert_eq!(crate::it_tests::ber::hex(&compile("(cn=foo)")), "a3090402636e0403666f6f", "the RFC 4511 encoding of equalityMatch");
    assert_eq!(compile("(uid=*)"), oct(0x87, b"uid"));
    assert_eq!(compile("(a>=1)"), pair(0xa5, "a", "1"));
    assert_eq!(compile("(a<=1)"), pair(0xa6, "a", "1"));
    assert_eq!(compile("(a~=1)"), pair(0xa8, "a", "1"));
    assert_eq!(compile("(cn=caf\u{e9})"), eq("cn", "caf\u{e9}"));
    assert_eq!(compile("(cn=)"), eq("cn", ""));
    assert_eq!(compile("((a=b))"), eq("a", "b"), "redundant parentheses");
}

#[test]
fn boolean_operators() {
    assert_eq!(compile("(&(a=b)(c=d))"), tlv(0xa0, &cat(&[eq("a", "b"), eq("c", "d")])));
    assert_eq!(compile("(|(a=b)(c=d))"), tlv(0xa1, &cat(&[eq("a", "b"), eq("c", "d")])));
    assert_eq!(compile("(!(c=d))"), tlv(0xa2, &eq("c", "d")));
    assert_eq!(compile("(&(a=b)(!(c=d)))"), tlv(0xa0, &cat(&[eq("a", "b"), tlv(0xa2, &eq("c", "d"))])));
    assert_eq!(compile("(&)"), tlv(0xa0, &[]), "an empty AND");
    let nested = compile("(|(&(a=b)(c=*))(d=e))");
    assert_eq!(nested, tlv(0xa1, &cat(&[tlv(0xa0, &cat(&[eq("a", "b"), oct(0x87, b"c")])), eq("d", "e")])));
}

#[test]
fn substrings() {
    assert_eq!(compile("(cn=a*b*c)"), substr("cn", &[(0x80, "a"), (0x81, "b"), (0x82, "c")]));
    assert_eq!(compile("(cn=a*)"), substr("cn", &[(0x80, "a")]));
    assert_eq!(compile("(cn=*a)"), substr("cn", &[(0x82, "a")]));
    assert_eq!(compile("(cn=*a*)"), substr("cn", &[(0x81, "a")]));
    assert_eq!(compile("(cn=a**b)"), substr("cn", &[(0x80, "a"), (0x82, "b")]), "empty parts are dropped");
    assert_eq!(compile("(cn=**)"), substr("cn", &[]));
    assert_eq!(compile("(cn=a\\2ab*c)"), substr("cn", &[(0x80, "a*b"), (0x82, "c")]), "an escaped star is data");
}

#[test]
fn extensible_match() {
    assert_eq!(compile("(cn:dn:2.4.6.8.10:=Dino)"), ext("2.4.6.8.10", "cn", "Dino", true));
    assert_eq!(compile("(cn:2.4.6.8.10:=Dino)"), ext("2.4.6.8.10", "cn", "Dino", false));
    assert_eq!(compile("(cn:=x)"), ext("", "cn", "x", false));
    assert_eq!(compile("(cn:dn:=x)"), ext("", "cn", "x", true));
    assert_eq!(compile("(:dn:2.4.6:=x)"), ext("2.4.6", "", "x", true));
    assert_eq!(compile("(:2.4.6:=x)"), ext("2.4.6", "", "x", false));
    assert_eq!(compile("(:=x)"), ext("", "", "x", false));
    assert_eq!(compile("(member:1.2.840.113556.1.4.1941:=cn=x)"), ext("1.2.840.113556.1.4.1941", "member", "cn=x", false));
    assert_eq!(compile("(cn:=a\\2ab)"), ext("", "cn", "a*b", false));
}

#[test]
fn escapes_in_values() {
    assert_eq!(compile("(a=\\28x\\29)"), eq("a", "(x)"));
    assert_eq!(compile("(a=\\2A\\5C\\5c\\00)"), eq("a", "*\\\\\0"));
    assert_eq!(compile("(a=\\c3\\a9)"), eq("a", "\u{e9}"));
}

#[test]
fn syntax_errors() {
    let cases = [
        ("", "ldap: filter does not start with an '('"),
        ("cn=foo", "ldap: filter does not start with an '('"),
        ("(", "ldap: error reading rune at position 1"),
        ("(cn=foo", "ldap: unexpected end of filter"),
        ("(cn=foo))", "ldap: finished compiling filter with extra at end: )"),
        ("(cn=foo)x(", "ldap: finished compiling filter with extra at end: x("),
        ("(a)", "ldap: error parsing filter"),
        ("(a>b)", "ldap: error parsing filter"),
        ("(a<b)", "ldap: error parsing filter"),
        ("(a~b)", "ldap: error parsing filter"),
        ("(&(a=b)", "ldap: unexpected end of filter"),
        ("(&(a=b)x)", "ldap: expected ')' at position 7"),
        ("((a=b)x", "ldap: expected ')' at position 6"),
        ("((a=b)", "ldap: unexpected end of filter"),
        ("(!(a=b)", "ldap: unexpected end of filter"),
        ("(!(a=b))x", "ldap: finished compiling filter with extra at end: x"),
        ("(\u{fffd}x=y)", "ldap: error reading rune at position 1"),
        ("(a\u{fffd}=b)", "ldap: error reading rune at position 2"),
        ("(a=b\u{fffd})", "ldap: error reading rune at position 4"),
    ];
    for (f, want) in cases {
        let error = go_ldap::compile_filter(f).expect_err(f);
        assert!(go_ldap::is_error_with_code(&error, go_ldap::ERROR_FILTER_COMPILE), "{:?}: {}", f, error);
        assert_eq!(error.to_string(), format!("LDAP Result Code 201 \"Filter Compile Error\": {}", want), "CompileFilter({:?})", f);
    }
}

#[test]
fn escape_errors() {
    let pre = "ldap: invalid characters for escape in filter: ";
    let cases = [
        ("(a=\\)", "ldap: invalid characters for escape in filter: EOF".to_string()),
        ("(a=\\0)", "ldap: missing characters for escape in filter".to_string()),
        ("(a=\\zz)", format!("{}encoding/hex: invalid byte: U+007A 'z'", pre)),
        ("(a=\\0z)", format!("{}encoding/hex: invalid byte: U+007A 'z'", pre)),
        ("(a=\\\u{1}0)", format!("{}encoding/hex: invalid byte: U+0001", pre)),
        ("(a=b\\zz*c)", format!("{}encoding/hex: invalid byte: U+007A 'z'", pre)),
        ("(a=b*\\0)", "ldap: missing characters for escape in filter".to_string()),
        ("(a:=\\zz)", format!("{}encoding/hex: invalid byte: U+007A 'z'", pre)),
    ];
    for (f, want) in cases {
        let error = go_ldap::compile_filter(f).expect_err(f);
        assert_eq!(error.to_string(), format!("LDAP Result Code 201 \"Filter Compile Error\": {}", want), "CompileFilter({:?})", f);
    }
}
