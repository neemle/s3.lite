use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::lifecycle::error::errorf_xml::end_tag_position;
use crate::internal::bucket::lifecycle::error::xml_token::XmlToken;
use crate::internal::bucket::lifecycle::error::xml_unmarshaler::XmlUnmarshaler;
use crate::internal::bucket::lifecycle::error::xml_decoder::XmlDecoder;

/// encoding/xml.Decoder input: the tokens of a whole document, and the syntax error that ended the tokenizing early.
pub(crate) struct XmlDocument {
    pub(super) tokens: Vec<XmlToken>,
    pub(super) error: Option<String>,
}

impl XmlDocument {
/// Decode reads the first top level element into `target`.
    pub fn decode_value<T: XmlUnmarshaler + ?Sized>(self, target: &mut T) -> Result<()> {
        let first_start = self.tokens.iter().enumerate().find_map(|(index, token)| match token {
            XmlToken::StartElement(start) => Some((index, start)),
            _ => None,
        });
        let Some((index, start)) = first_start else {
            return Err(self.error.map_or_else(|| anyhow::anyhow!("EOF"), |message| anyhow::anyhow!("{}", message)));
        };
        let content = &self.tokens[index + 1..];
        let end = end_tag_position(content);
        if end == content.len() {
            let message = self.error.clone().unwrap_or_else(|| "XML syntax error: unexpected EOF".to_string());
            return Err(anyhow::anyhow!("{}", message));
        }
        let mut decoder = XmlDecoder { tokens: content[..end].to_vec(), pos: 0 };
        target.unmarshal_xml(&mut decoder, start)
    }
}
