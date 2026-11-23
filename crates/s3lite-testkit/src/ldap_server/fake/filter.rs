use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::ldap_server::fake::decode_result::{entry, substr_match, substring_pattern};
use crate::ldap_server::fake::entry::Entry;

// ------------------------------------------------------------------------------------------------
// filters
// ------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Box<Filter>),
    Eq(String, String),
    Ge(String, String),
    Le(String, String),
    Approx(String, String),
    Present(String),
    /// attribute, parts as (tag, text): 0x80 initial, 0x81 any, 0x82 final
    Substr(String, Vec<(u8, String)>),
    /// matching rule, attribute, value, dnAttributes
    Ext(String, String, String, bool),
}

impl Filter {
pub fn decode(element: &El) -> Filter {
        // primitive elements (present) carry text, not children
        let kids = if element.tag & 0x20 != 0 { element.kids() } else { Vec::new() };
        let pair = |kids: &[El]| (kids[0].text(), kids[1].text());
        match element.tag {
            0xa0 => Filter::And(kids.iter().map(Filter::decode).collect()),
            0xa1 => Filter::Or(kids.iter().map(Filter::decode).collect()),
            0xa2 => Filter::Not(Box::new(Filter::decode(&kids[0]))),
            0xa3 => Filter::Eq(pair(&kids).0, pair(&kids).1),
            0xa4 => Filter::Substr(kids[0].text(), kids[1].kids().iter().map(|part| (part.tag, part.text())).collect()),
            0xa5 => Filter::Ge(pair(&kids).0, pair(&kids).1),
            0xa6 => Filter::Le(pair(&kids).0, pair(&kids).1),
            0x87 => Filter::Present(element.text()),
            0xa8 => Filter::Approx(pair(&kids).0, pair(&kids).1),
            0xa9 => Filter::decode_extensible(&kids),
            tag => panic!("fake server: unknown filter tag {tag:#x}"),
        }
    }

fn decode_extensible(kids: &[El]) -> Filter {
        let text_of = |tag: u8| kids.iter().find(|kid| kid.tag == tag).map(super::super::ber::El::text).unwrap_or_default();
        Filter::Ext(text_of(0x81), text_of(0x82), text_of(0x83), kids.iter().any(|kid| kid.tag == 0x84 && kid.content == [0xff]))
    }

/// Does the entry match? Attribute names and values compare case-insensitively (like caseIgnoreMatch).
    pub fn matches(&self, entry: &Entry) -> bool {
        let values = |attribute: &str| entry.values(attribute);
        match self {
            Filter::And(filters) => filters.iter().all(|filter| filter.matches(entry)),
            Filter::Or(filters) => filters.iter().any(|filter| filter.matches(entry)),
            Filter::Not(filter) => !filter.matches(entry),
            Filter::Eq(attribute, wanted) | Filter::Approx(attribute, wanted) => values(attribute).iter().any(|value| value.eq_ignore_ascii_case(wanted)),
            Filter::Ge(attribute, wanted) => values(attribute).iter().any(|value| value.to_lowercase() >= wanted.to_lowercase()),
            Filter::Le(attribute, wanted) => values(attribute).iter().any(|value| value.to_lowercase() <= wanted.to_lowercase()),
            Filter::Present(attribute) => attribute.eq_ignore_ascii_case("objectclass") || !values(attribute).is_empty(),
            Filter::Substr(attribute, parts) => values(attribute).iter().any(|value| substr_match(&value.to_lowercase(), parts)),
            Filter::Ext(..) => false,
        }
    }
}

impl std::fmt::Display for Filter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let list = |filters: &[Filter]| filters.iter().map(std::string::ToString::to_string).collect::<String>();
        match self {
            Filter::And(filters) => write!(f, "(&{})", list(filters)),
            Filter::Or(filters) => write!(f, "(|{})", list(filters)),
            Filter::Not(filter) => write!(f, "(!{filter})"),
            Filter::Eq(attribute, value) => write!(f, "({attribute}={value})"),
            Filter::Ge(attribute, value) => write!(f, "({attribute}>={value})"),
            Filter::Le(attribute, value) => write!(f, "({attribute}<={value})"),
            Filter::Approx(attribute, value) => write!(f, "({attribute}~={value})"),
            Filter::Present(attribute) => write!(f, "({attribute}=*)"),
            Filter::Substr(attribute, parts) => write!(f, "({attribute}={})", substring_pattern(parts)),
            Filter::Ext(rule, attribute, value, dn_attributes) => {
                let rule = if rule.is_empty() { String::new() } else { format!(":{rule}") };
                write!(f, "({attribute}{}{rule}:={value})", if *dn_attributes { ":dn" } else { "" })
            }
        }
    }
}
