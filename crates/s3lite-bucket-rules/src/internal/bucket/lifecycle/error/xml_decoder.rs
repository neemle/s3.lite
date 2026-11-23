use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::lifecycle::error::errorf_xml::end_tag_position;
use crate::internal::bucket::lifecycle::error::xml_start_element::XmlStartElement;
use crate::internal::bucket::lifecycle::error::xml_token::XmlToken;
use crate::internal::bucket::lifecycle::error::xml_unmarshaler::XmlUnmarshaler;

/// encoding/xml.Decoder over the content of one element (without its own end tag).
pub struct XmlDecoder {
    pub(super) tokens: Vec<XmlToken>,
    pub(super) pos: usize,
}

impl XmlDecoder {
/// The next start element of the content, skipping every other token; `None` at the end of the content.
    pub(crate) fn next_start(&mut self) -> Option<XmlStartElement> {
        while let Some(token) = self.tokens.get(self.pos) {
            self.pos += 1;
            if let XmlToken::StartElement(start) = token {
                return Some(start.clone());
            }
        }
        None
    }

/// Skip reads tokens until it has consumed the end element matching the most
    /// recent start element already consumed.
    pub fn skip(&mut self) {
        self.take_content();
    }

/// Consumes the rest of the element whose start tag was just read and returns its content without the end tag.
    /// A document is checked to be balanced before decoding, so the end tag is always there.
    fn take_content(&mut self) -> Vec<XmlToken> {
        let rest = &self.tokens[self.pos..];
        let end = end_tag_position(rest);
        let content = rest[..end].to_vec();
        self.pos = (self.pos + end + 1).min(self.tokens.len());
        content
    }

/// DecodeElement reads the next element (whose start has already been consumed) into v.
    pub(crate) fn decode_element<T: XmlUnmarshaler + ?Sized>(&mut self, target: &mut T, start: &XmlStartElement) -> Result<()> {
        let content = self.take_content();
        let mut child_decoder = XmlDecoder { tokens: content, pos: 0 };
        target.unmarshal_xml(&mut child_decoder, start)
    }

/// The character data of the element whose start tag was just read (consumes the element).
    pub(crate) fn element_text(&mut self) -> String {
        let content = self.take_content();
        XmlDecoder { tokens: content, pos: 0 }.chardata()
    }

/// concatenated character data directly inside the current element (consumes the element).
    pub(crate) fn chardata(&mut self) -> String {
        let mut depth = 0;
        let mut text = String::new();
        for token in &self.tokens[self.pos..] {
            match token {
                XmlToken::StartElement(_) => depth += 1,
                XmlToken::EndElement => depth -= 1,
                XmlToken::CharData(characters) if depth == 0 => text.push_str(characters),
                _ => {}
            }
        }
        self.pos = self.tokens.len();
        text
    }
}
