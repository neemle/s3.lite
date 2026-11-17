//! s3lite-xmlio: the XML bytes of the S3 REST responses and of the bucket configs stored in `.minio.sys`.
//!
//! The S3 wire form is the byte form of Go's `encoding/xml` (golden_xml pins it): `<X></X>` for empty elements and
//! `&#34;` `&#39;` `&#x9;` `&#xA;` `&#xD;` escapes. quick-xml serde writes `<X/>` and `&quot;`, so [`marshal`] rewrites its
//! output once (module `gostyle`). The read side is quick-xml serde as it is; [`decode_first`] reads the first element of
//! a stream like `xml.Decoder.Decode` does and [`root_name`] is the root element check of `XMLName`.
mod gostyle;
mod read;

use anyhow::{anyhow, Result};
pub use gostyle::{go_style, go_style_lenient};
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

pub(crate) fn syntax_error<E: std::fmt::Display>(e: E) -> anyhow::Error {
    anyhow::Error::new(SyntaxError { msg: e.to_string(), line: 0 })
}

/// Replace the characters XML 1.0 does not allow by U+FFFD, like Go's `EscapeText`.
fn sanitize(s: String) -> String {
    let bad = |c: char| {
        !(matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}') || c >= '\u{10000}')
    };
    if s.chars().any(bad) {
        s.chars().map(|c| if bad(c) { '\u{FFFD}' } else { c }).collect()
    } else {
        s
    }
}

/// The XML encoding of `v` in Go's byte form.
pub fn marshal<T: serde::Serialize + ?Sized>(v: &T) -> Result<Vec<u8>> {
    let s = quick_xml::se::to_string(v).map_err(|e| anyhow!("xml: {}", e))?;
    Ok(sanitize(go_style(&s)).into_bytes())
}

/// [`marshal`] for a value whose root element name differs from the serde name of its type (Go's `XMLName`).
pub fn marshal_with_root<T: serde::Serialize + ?Sized>(root: &str, v: &T) -> Result<Vec<u8>> {
    let s = quick_xml::se::to_string_with_root(root, v).map_err(|e| anyhow!("xml: {}", e))?;
    Ok(sanitize(go_style(&s)).into_bytes())
}

/// The ListObjects encoder of s3.lite (Go's forked `xxml`): control characters 0x00..0x07 are written as numeric
/// references instead of U+FFFD.
pub fn marshal_lenient<T: serde::Serialize + ?Sized>(v: &T) -> Result<Vec<u8>> {
    let s = quick_xml::se::to_string(v).map_err(|e| anyhow!("xml: {}", e))?;
    Ok(go_style_lenient(&s).into_bytes())
}
