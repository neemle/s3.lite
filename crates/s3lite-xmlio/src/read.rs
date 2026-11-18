//! The read side: quick-xml serde with the entry points the handlers use.
use crate::SyntaxError;
use anyhow::Result;
use quick_xml::events::{BytesRef, Event};
use quick_xml::Reader;
use serde::de::DeserializeOwned;
use std::ops::Range;

fn syntax_error(message: impl std::fmt::Display) -> anyhow::Error {
    anyhow::Error::new(SyntaxError { msg: message.to_string(), line: 0 })
}

fn strip_bom(data: &[u8]) -> &[u8] {
    data.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(data)
}

fn from_slice<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    let text = std::str::from_utf8(data).map_err(|error| syntax_error(format!("invalid UTF-8: {error}")))?;
    quick_xml::de::from_str::<T>(text).map_err(syntax_error)
}

/// Parse a whole XML document (a leading BOM is skipped, an empty input is an EOF syntax error).
pub fn unmarshal<T: DeserializeOwned>(data: &[u8]) -> Result<T> {
    let data = strip_bom(data);
    if data.iter().all(u8::is_ascii_whitespace) {
        return Err(syntax_error("EOF"));
    }
    from_slice(data)
}

/// The byte range of the first element of the document (up to the end tag that closes it).
fn first_element(data: &[u8]) -> Result<Range<usize>> {
    let mut reader = Reader::from_reader(data);
    let (mut start, mut depth, mut buffer) = (0, 0usize, Vec::new());
    loop {
        buffer.clear();
        let before = reader.buffer_position() as usize;
        match reader.read_event_into(&mut buffer).map_err(syntax_error)? {
            Event::Start(_) => {
                if depth == 0 {
                    start = before;
                }
                depth += 1;
            }
            Event::Empty(_) if depth == 0 => return Ok(before..reader.buffer_position() as usize),
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return Ok(start..reader.buffer_position() as usize);
                }
            }
            Event::Eof if depth == 0 => return Err(syntax_error("EOF")),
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
    let mut reader = Reader::from_reader(strip_bom(data));
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_event_into(&mut buffer).ok()? {
            Event::Start(element) | Event::Empty(element) => return Some(element.local_name().into_inner().to_string()),
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// The text a quick-xml general reference event stands for: the reader delivers `&amp;`, `&#34;` and the like as
/// `Event::GeneralRef` between the `Event::Text` pieces, where encoding/xml hands over one unescaped CharData. `&#34;` /
/// `&#x22;` and the five predefined entities are text; an unknown entity or a bad number is an error text.
pub fn ref_text(reference: &BytesRef<'_>) -> std::result::Result<String, String> {
    if let Some(character) = reference.resolve_char_ref().map_err(|error| error.to_string())? {
        return Ok(character.to_string());
    }
    let name = reference.xml10_content();
    quick_xml::escape::unescape(&format!("&{name};")).map(std::borrow::Cow::into_owned).map_err(|error| error.to_string())
}
