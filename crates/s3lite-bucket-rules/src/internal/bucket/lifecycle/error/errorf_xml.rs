use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::lifecycle::error::error::Error;
use crate::internal::bucket::lifecycle::error::xml_name::XmlName;
use crate::internal::bucket::lifecycle::error::xml_start_element::XmlStartElement;
use crate::internal::bucket::lifecycle::error::xml_token::XmlToken;
use crate::internal::bucket::lifecycle::error::xml_marshaler::XmlMarshaler;
use crate::internal::bucket::lifecycle::error::xml_document::XmlDocument;
use crate::internal::bucket::lifecycle::error::xml_encoder::XmlEncoder;

/// Errorf - formats according to a format specifier and returns
/// the string as a value that satisfies error of type tagging.Error
// Go: Errorf(format, a...) ; Rust callers pass an already formatted string (format!(..)).
pub fn errorf(format: String) -> anyhow::Error {
    anyhow::Error::new(Error { err: Some(anyhow::anyhow!(format)) })
}

pub(crate) fn xml_start(local: &str) -> XmlStartElement {
    XmlStartElement { name: XmlName { space: String::new(), local: local.to_string() } }
}

pub(crate) fn xml_new_decoder<R: std::io::Read>(reader: R) -> XmlDocument {
    let mut rd = quick_xml::Reader::from_reader(std::io::BufReader::new(reader));
    let mut buffer = Vec::new();
    let mut tokens = Vec::new();
    let mut error = None;
    loop {
        buffer.clear();
        let event = match rd.read_event_into(&mut buffer) {
            Err(parse_error) => {
                error = Some(format!("XML syntax error: {}", parse_error));
                break;
            }
            Ok(event) => event,
        };
        match push_event_tokens(event, &mut tokens) {
            Ok(true) => {}
            Ok(false) => break,
            Err(parse_error) => {
                error = Some(parse_error);
                break;
            }
        }
    }
    XmlDocument { tokens, error }
}

/// Appends the tokens `event` stands for and tells whether more events follow (`false` at the end of the document);
/// the error is the syntax error message.
fn push_event_tokens(event: quick_xml::events::Event, tokens: &mut Vec<XmlToken>) -> std::result::Result<bool, String> {
    use quick_xml::events::Event;
    match event {
        Event::Eof => return Ok(false),
        Event::Start(tag) => {
            let n = tag.local_name().as_ref().to_string();
            tokens.push(XmlToken::StartElement(xml_start(&n)));
        }
        Event::End(_) => tokens.push(XmlToken::EndElement),
        Event::Empty(tag) => {
            let n = tag.local_name().as_ref().to_string();
            tokens.push(XmlToken::StartElement(xml_start(&n)));
            tokens.push(XmlToken::EndElement);
        }
        Event::Text(text) => tokens.push(XmlToken::CharData(text.into_inner().into_owned())),
        Event::GeneralRef(reference) => match s3lite_xmlio::ref_text(&reference) {
            Ok(reference_text) => tokens.push(XmlToken::CharData(reference_text)),
            Err(tag) => return Err(format!("XML syntax error: {}", tag)),
        },
        Event::CData(cdata) => tokens.push(XmlToken::CharData(cdata.into_inner().into_owned())),
        Event::Comment(_) => tokens.push(XmlToken::Comment),
        Event::Decl(_) | Event::PI(_) => tokens.push(XmlToken::ProcInst),
        Event::DocType(_) => tokens.push(XmlToken::Directive),
    }
    Ok(true)
}

/// Position of the end tag that closes the element whose start tag was read just before `tokens`; the length of
/// `tokens` when the tokens end first.
pub(super) fn end_tag_position(tokens: &[XmlToken]) -> usize {
    let mut depth = 1;
    tokens
        .iter()
        .position(|token| {
            match token {
                XmlToken::StartElement(_) => depth += 1,
                XmlToken::EndElement => depth -= 1,
                _ => {}
            }
            depth == 0
        })
        .unwrap_or(tokens.len())
}

pub(crate) fn xml_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&#34;"),
            '\'' => escaped.push_str("&#39;"),
            '\t' => escaped.push_str("&#x9;"),
            '\n' => escaped.push_str("&#xA;"),
            '\r' => escaped.push_str("&#xD;"),
            character => escaped.push(character),
        }
    }
    escaped
}

/// xml.Marshal(v) for a root element called `name`
pub fn xml_marshal(marshaler: &dyn XmlMarshaler, name: &str) -> anyhow::Result<String> {
    let mut encoder = XmlEncoder::new();
    marshaler.marshal_xml(&mut encoder, xml_start(name));
    Ok(encoder.buf)
}
