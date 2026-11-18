//! The read side: quick-xml serde with the entry points the handlers use.
use crate::{syntax_error, SyntaxError};
use anyhow::Result;
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::de::DeserializeOwned;
use std::ops::Range;

fn eof_error() -> anyhow::Error {
    anyhow::Error::new(SyntaxError { msg: "EOF".to_string(), line: 0 })
}

fn strip_bom(data: &[u8]) -> &[u8] {
    data.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(data)
}

fn from_slice<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    let text = std::str::from_utf8(data).map_err(|error| syntax_error(format!("invalid UTF-8: {}", error)))?;
    quick_xml::de::from_str::<T>(text).map_err(syntax_error)
}

/// Parse a whole XML document (a leading BOM is skipped, an empty input is an EOF syntax error).
pub fn unmarshal<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    let data = strip_bom(data);
    if data.iter().all(u8::is_ascii_whitespace) {
        return Err(eof_error());
    }
    from_slice(data)
}

/// The byte range of the first element of the document (up to the end tag that closes it).
fn first_element(data: &[u8]) -> Result<Range<usize>> {
    let mut rd = Reader::from_reader(data);
    let (mut start, mut depth, mut buffer) = (None, 0i64, Vec::new());
    loop {
        buffer.clear();
        let before = rd.buffer_position() as usize;
        match rd.read_event_into(&mut buffer).map_err(syntax_error)? {
            Event::Start(_) => {
                start.get_or_insert(before);
                depth += 1;
            }
            Event::Empty(_) if depth == 0 => return Ok(before..rd.buffer_position() as usize),
            Event::End(_) => {
                depth -= 1;
                if depth <= 0 {
                    return Ok(start.unwrap_or(before)..rd.buffer_position() as usize);
                }
            }
            Event::Eof if start.is_none() => return Err(eof_error()),
            Event::Eof => return Err(syntax_error("unexpected EOF")),
            _ => {}
        }
    }
}

/// Decode the first element of the document and ignore what follows it (`xml.Decoder.Decode`).
pub fn decode_first<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    let data = strip_bom(data);
    let span = first_element(data)?;
    from_slice(&data[span])
}

/// The local name of the first element of the document; `None` when there is none or the document does not parse
/// that far (the decoder reports those errors).
pub fn root_name(data: &[u8]) -> Option<String> {
    let mut rd = Reader::from_reader(strip_bom(data));
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match rd.read_event_into(&mut buffer).ok()? {
            Event::Start(element) | Event::Empty(element) => {
                let name = element.name().as_ref().to_owned();
                return Some(name.rsplit(':').next().unwrap_or(&name).to_string());
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Default, Deserialize, PartialEq)]
    #[serde(rename = "Tagging")]
    struct T {
        #[serde(rename = "A", default)]
        text: String,
    }

    #[test]
    fn unmarshal_and_decode_first_agree() {
        let doc = b"\xEF\xBB\xBF<?xml version=\"1.0\"?><!-- c --><Tagging><A>x</A></Tagging>";
        assert_eq!(unmarshal::<T>(doc).unwrap().text, "x");
        assert_eq!(decode_first::<T>(doc).unwrap().text, "x");
    }

    #[test]
    fn decode_first_ignores_trailing_content() {
        let doc = b"  <Tagging><A>x</A></Tagging><Other/>garbage";
        assert_eq!(decode_first::<T>(doc).unwrap().text, "x");
        assert_eq!(decode_first::<T>(b"<Tagging/>").unwrap(), T::default());
    }

    #[test]
    fn empty_and_truncated_input() {
        let error = decode_first::<T>(b"  ").unwrap_err();
        assert_eq!(error.downcast_ref::<SyntaxError>().unwrap().msg, "EOF");
        let error = unmarshal::<T>(b"").unwrap_err();
        assert_eq!(error.downcast_ref::<SyntaxError>().unwrap().msg, "EOF");
        assert!(decode_first::<T>(b"<Tagging><A>").is_err());
    }

    #[test]
    fn root_name_skips_prolog_and_prefix() {
        assert_eq!(root_name(b"<?xml version=\"1.0\"?><x:Tagging xmlns:x=\"u\"/>").as_deref(), Some("Tagging"));
        assert_eq!(root_name(b"  "), None);
        assert_eq!(root_name(b"<a><b></a>").as_deref(), Some("a"));
    }
}

/// The text a quick-xml general reference event stands for: the reader delivers `&amp;`, `&#34;` and the like as
/// `Event::GeneralRef` between the `Event::Text` pieces, where encoding/xml hands over one unescaped CharData. `&#34;` /
/// `&#x22;` and the five predefined entities are text; an unknown entity or a bad number is an error text.
pub fn ref_text(bytes_ref: &quick_xml::events::BytesRef<'_>) -> std::result::Result<String, String> {
    if let Some(character) = bytes_ref.resolve_char_ref().map_err(|error| error.to_string())? {
        return Ok(character.to_string());
    }
    let name = bytes_ref.xml10_content();
    quick_xml::escape::unescape(&format!("&{name};")).map(std::borrow::Cow::into_owned).map_err(|error| error.to_string())
}
