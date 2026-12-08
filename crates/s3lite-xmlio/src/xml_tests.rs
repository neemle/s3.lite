//! The unit tests of s3lite-xmlio, the XML byte contract: `encoding/xml` output form on the write side, first-element decoding on
//! the read side.
use quick_xml::events::Event;
use quick_xml::Reader;
use crate::{decode_first, marshal, ref_text, root_name, unmarshal, Name, SyntaxError, HEADER};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Serialize)]
#[serde(rename = "Root")]
struct Root {
    #[serde(rename = "@xmlns")]
    namespace: &'static str,
    #[serde(rename = "Text")]
    text: String,
    #[serde(rename = "Empty")]
    empty: String,
    #[serde(rename = "Item")]
    item: Item,
}

#[derive(Serialize)]
struct Item {
    #[serde(rename = "@note")]
    note: String,
}

fn root(text: &str, note: &str) -> Root {
    Root { namespace: "http://s3.amazonaws.com/doc/2006-03-01/", text: text.to_string(), empty: String::new(), item: Item { note: note.to_string() } }
}

fn text_of(text: &str) -> String {
    let xml = String::from_utf8(marshal(&Probe::Document(root(text, ""))).unwrap()).unwrap();
    let inner = xml.split_once("<Text>").unwrap().1;
    inner.split_once("</Text>").unwrap().0.to_string()
}

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(rename = "Tagging")]
struct Tagging {
    #[serde(rename = "A", default)]
    text: String,
}

/// One serializable type for every `marshal` call: llvm-cov counts a generic function per instantiation.
enum Probe {
    Document(Root),
    Refuse,
}

impl Serialize for Probe {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Probe::Document(root) => root.serialize(serializer),
            Probe::Refuse => Err(serde::ser::Error::custom("refused")),
        }
    }
}

#[test]
fn empty_elements_are_written_as_start_end_pairs() {
    let xml = String::from_utf8(marshal(&Probe::Document(root("t", ""))).unwrap()).unwrap();
    assert_eq!(
        xml,
        "<Root xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Text>t</Text><Empty></Empty><Item note=\"\"></Item></Root>"
    );
}

#[test]
fn character_data_is_escaped_like_the_reference() {
    assert_eq!(text_of("\"'&<>\t\n\r"), "&#34;&#39;&amp;&lt;&gt;&#x9;&#xA;&#xD;");
    assert_eq!(text_of("&quot; and &#xA; stay text"), "&amp;quot; and &amp;#xA; stay text");
    assert_eq!(text_of("plain \u{e9}\u{1F600}"), "plain \u{e9}\u{1F600}");
}

#[test]
fn attribute_values_are_escaped_like_the_reference() {
    let xml = String::from_utf8(marshal(&Probe::Document(root("t", "\"x'\n\t\r&"))).unwrap()).unwrap();
    assert!(xml.contains("<Item note=\"&#34;x&#39;&#xA;&#x9;&#xD;&amp;\"></Item>"), "{xml}");
}

#[test]
fn bytes_that_are_not_utf8_become_replacement_characters() {
    // The escaped String the server holds for the bytes ff fe 'a' e2 82 c3 a9: U+FDD0 followed by U+F700 + byte.
    let escaped = "\u{FDD0}\u{F7FF}\u{FDD0}\u{F7FE}a\u{FDD0}\u{F7E2}\u{FDD0}\u{F782}\u{e9}";
    assert_eq!(text_of(escaped), "\u{FFFD}\u{FFFD}a\u{FFFD}\u{FFFD}\u{e9}");
    // A genuine U+FDD0 is doubled by the escape; a lone one (and one before an ordinary character) is kept.
    assert_eq!(text_of("x\u{FDD0}\u{FDD0}y"), "x\u{FDD0}y");
    assert_eq!(text_of("z\u{FDD0}"), "z\u{FDD0}");
    assert_eq!(text_of("\u{FDD0}q"), "\u{FDD0}q");
}

#[test]
fn characters_outside_the_xml_range_become_replacement_characters() {
    assert_eq!(text_of("a\u{1}b\u{B}c\u{FFFE}d\u{FFFF}e\u{FFFD}"), "a\u{FFFD}b\u{FFFD}c\u{FFFD}d\u{FFFD}e\u{FFFD}");
}

#[test]
fn a_serializer_error_is_reported_with_the_xml_prefix() {
    assert_eq!(marshal(&Probe::Refuse).unwrap_err().to_string(), "xml: refused");
}

#[test]
fn header_is_the_declaration_line() {
    assert_eq!(HEADER, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
}

#[test]
fn name_is_a_plain_value() {
    let name = Name { space: "urn:x".to_string(), local: "Root".to_string() };
    assert_eq!(name.clone(), name);
    assert_ne!(name, Name::default());
    assert!(format!("{name:?}").contains("Root"));
    assert_eq!(HashSet::from([name.clone(), name]).len(), 1);
}

#[test]
fn unmarshal_and_decode_first_agree_and_skip_the_prolog() {
    let doc = b"\xEF\xBB\xBF<?xml version=\"1.0\"?><!-- c --><Tagging><A>x</A></Tagging>";
    assert_eq!(unmarshal::<Tagging>(doc).unwrap().text, "x");
    assert_eq!(decode_first::<Tagging>(doc).unwrap().text, "x");
}

#[test]
fn decode_first_ignores_what_follows_the_first_element() {
    assert_eq!(decode_first::<Tagging>(b"  <Tagging><A>x</A></Tagging><Other/>garbage").unwrap().text, "x");
    assert_eq!(decode_first::<Tagging>(b"<Tagging/>").unwrap(), Tagging::default());
    assert_eq!(decode_first::<Tagging>(b"<Tagging><B/><A>y</A></Tagging>").unwrap().text, "y");
}

fn syntax_message(error: &anyhow::Error) -> String {
    error.downcast_ref::<SyntaxError>().expect("a syntax error").msg.clone()
}

#[test]
fn empty_input_is_an_eof_syntax_error() {
    assert_eq!(syntax_message(&decode_first::<Tagging>(b"  ").unwrap_err()), "EOF");
    assert_eq!(syntax_message(&unmarshal::<Tagging>(b"").unwrap_err()), "EOF");
    assert_eq!(syntax_message(&unmarshal::<Tagging>(b"\xEF\xBB\xBF \n").unwrap_err()), "EOF");
}

#[test]
fn truncated_and_malformed_input_are_syntax_errors() {
    assert_eq!(syntax_message(&decode_first::<Tagging>(b"<Tagging><A>").unwrap_err()), "unexpected EOF");
    assert!(decode_first::<Tagging>(b"</Tagging>").is_err());
    assert!(!syntax_message(&unmarshal::<Tagging>(b"<Tagging><A>x</B></Tagging>").unwrap_err()).is_empty());
    assert!(syntax_message(&unmarshal::<Tagging>(b"<Tagging><A>\xff</A></Tagging>").unwrap_err()).starts_with("invalid UTF-8"));
}

#[test]
fn syntax_error_displays_like_the_reference() {
    let error = SyntaxError { msg: "boom".to_string(), line: 3 };
    assert_eq!(error.to_string(), "XML syntax error on line 3: boom");
    assert_eq!(error.clone(), error);
    assert_eq!(SyntaxError::default().line, 0);
    assert!(format!("{error:?}").contains("boom"));
}

#[test]
fn root_name_skips_prolog_and_prefix() {
    assert_eq!(root_name(b"<?xml version=\"1.0\"?><x:Tagging xmlns:x=\"u\"/>").as_deref(), Some("Tagging"));
    assert_eq!(root_name(b"\xEF\xBB\xBF<Tagging><A/></Tagging>").as_deref(), Some("Tagging"));
    assert_eq!(root_name(b"<a><b></a>").as_deref(), Some("a"));
    assert_eq!(root_name(b"  "), None);
    assert_eq!(root_name(b"</a>"), None);
}

fn first_reference(xml: &str) -> Result<String, String> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event().unwrap() {
            Event::GeneralRef(reference) => return ref_text(&reference),
            Event::Eof => panic!("no reference in {xml}"),
            _ => {}
        }
    }
}

#[test]
fn ref_text_resolves_numbers_and_predefined_entities() {
    assert_eq!(first_reference("<a>&#34;</a>").unwrap(), "\"");
    assert_eq!(first_reference("<a>&#x41;</a>").unwrap(), "A");
    assert_eq!(first_reference("<a>&amp;</a>").unwrap(), "&");
    assert_eq!(first_reference("<a>&apos;</a>").unwrap(), "'");
}

#[test]
fn ref_text_rejects_unknown_entities_and_bad_numbers() {
    assert!(first_reference("<a>&nosuch;</a>").unwrap_err().contains("nosuch"));
    assert!(first_reference("<a>&#xD800;</a>").is_err());
}
