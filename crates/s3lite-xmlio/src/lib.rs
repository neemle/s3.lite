//! s3lite-xmlio: the XML bytes of the S3 REST responses and of the bucket configs stored in `.<vendor>.sys`.
//!
//! The S3 wire form is the byte form of `encoding/xml` (golden_xml pins it): `<X></X>` for empty elements and `&#34;`
//! `&#39;` `&#x9;` `&#xA;` `&#xD;` escapes. quick-xml serde writes `<X/>` and `&quot;`, so [`marshal`] rewrites its output
//! once (module `wire_style`). The read side is quick-xml serde as it is; [`decode_first`] reads the first element of a
//! stream like `xml.Decoder.Decode` does and [`root_name`] is the root element check of `XMLName`.
mod wire_style;
mod read;

use anyhow::{anyhow, Result};
pub use read::{decode_first, ref_text, root_name, unmarshal};

/// The XML declaration that precedes S3 response bodies.
pub const HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

/// An XML name; the placeholder type of the (serde skipped) `XMLName` fields of the response and config types.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Name {
    pub space: String,
    pub local: String,
}

/// A syntax error in an XML document (the type the API error mapping turns into `MalformedXML`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyntaxError {
    pub msg: String,
    pub line: i64,
}

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "XML syntax error on line {}: {}", self.line, self.msg)
    }
}

impl std::error::Error for SyntaxError {}

/// The XML encoding of `v` in the reference's byte form.
pub fn marshal<T: serde::Serialize + ?Sized>(value: &T) -> Result<Vec<u8>> {
    let xml = quick_xml::se::to_string(value).map_err(|error| anyhow!("xml: {}", error))?;
    Ok(wire_style::restyle(&xml).into_bytes())
}

#[cfg(test)]
mod xml_tests;
