use super::*;
use crate::ldap_server::ber::{oct, parse, seq, tlv};

fn decoded(bytes: &[u8]) -> Filter {
    Filter::decode(&parse(bytes).expect("an element").0)
}

fn pair(tag: u8, attribute: &str, value: &str) -> Vec<u8> {
    tlv(tag, &[oct(0x04, attribute.as_bytes()), oct(0x04, value.as_bytes())].concat())
}

// Every kind of filter of RFC 4511: what the client sent decodes to it, prints as the filter text and matches (or not) an entry.
#[test]
fn every_kind_of_filter_decodes_prints_and_matches() {
    let entry = Entry::new("cn=alice,dc=x", &[("cn", &["Alice"]), ("uid", &["b2"])]);
    let substring = |parts: &[Vec<u8>]| tlv(0xa4, &[oct(0x04, b"cn"), seq(parts)].concat());
    let cases: Vec<(Vec<u8>, &str, bool)> = vec![
        (pair(0xa3, "cn", "ALICE"), "(cn=ALICE)", true),
        (pair(0xa3, "cn", "bob"), "(cn=bob)", false),
        (pair(0xa5, "uid", "a"), "(uid>=a)", true),
        (pair(0xa5, "uid", "c"), "(uid>=c)", false),
        (pair(0xa6, "uid", "c"), "(uid<=c)", true),
        (pair(0xa6, "uid", "a"), "(uid<=a)", false),
        (pair(0xa8, "cn", "alice"), "(cn~=alice)", true),
        (oct(0x87, b"uid"), "(uid=*)", true),
        (oct(0x87, b"mail"), "(mail=*)", false),
        (oct(0x87, b"objectClass"), "(objectClass=*)", true),
        (tlv(0xa2, &pair(0xa3, "cn", "bob")), "(!(cn=bob))", true),
        (tlv(0xa0, &[pair(0xa3, "cn", "alice"), oct(0x87, b"uid")].concat()), "(&(cn=alice)(uid=*))", true),
        (tlv(0xa1, &[pair(0xa3, "cn", "bob"), oct(0x87, b"uid")].concat()), "(|(cn=bob)(uid=*))", true),
        (substring(&[oct(0x80, b"al"), oct(0x81, b"i"), oct(0x82, b"ce")]), "(cn=al*i*ce)", true),
        (substring(&[oct(0x81, b"lic")]), "(cn=*lic*)", true),
        (substring(&[oct(0x82, b"ce")]), "(cn=*ce)", true),
        (substring(&[oct(0x80, b"bo")]), "(cn=bo*)", false),
        (substring(&[oct(0x81, b"zz")]), "(cn=*zz*)", false),
        (substring(&[oct(0x80, b"al"), oct(0x82, b"zz")]), "(cn=al*zz)", false),
        (substring(&[oct(0x80, b"al"), oct(0x81, b"zz")]), "(cn=al*zz*)", false),
        (tlv(0xa9, &[oct(0x81, b"rule"), oct(0x82, b"cn"), oct(0x83, b"v"), tlv(0x84, &[0xff])].concat()), "(cn:dn:rule:=v)", false),
        (tlv(0xa9, &[oct(0x82, b"cn"), oct(0x83, b"v")].concat()), "(cn:=v)", false),
    ];
    for (bytes, text, matches) in cases {
        let filter = decoded(&bytes);
        assert_eq!(filter.to_string(), text);
        assert_eq!(filter.matches(&entry), matches, "{text}");
    }
}

#[test]
#[should_panic(expected = "unknown filter tag 0xb0")]
fn a_filter_of_a_kind_nobody_knows_stops_the_fake_server() {
    decoded(&tlv(0xb0, &[]));
}
