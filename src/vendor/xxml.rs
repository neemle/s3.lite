//! vendor shim `xxml` (owner: G3) -- stand-in for the minio fork of encoding/xml that
//! tolerates control characters in character data (used for ListObjects responses).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use crate::prelude::*;

pub use super::xml::{Attr, ByteSink, CharData, Comment, Directive, EndElement, Header, Name, ProcInst, StartElement, SyntaxError, Token, UnmarshalError};

/// Marshal returns the XML encoding of v; control characters are passed through untouched.
pub fn Marshal<T: serde::Serialize + ?Sized>(v: &T) -> Result<Vec<u8>> {
    let s = quick_xml::se::to_string(v).map_err(|e| anyhow!("xml: {}", e))?;
    Ok(s.into_bytes())
}

/// Unmarshal parses the XML-encoded data and stores the result in the value pointed to by v.
pub fn Unmarshal<T: serde::de::DeserializeOwned>(data: &[u8], v: &mut T) -> Result<()> {
    super::xml::Unmarshal(data, v)
}

/// An Encoder writes XML data to an output stream.
pub struct Encoder<W: ByteSink> {
    w: W,
    pub prefix: String,
    pub indent: String,
}

/// NewEncoder returns a new encoder that writes to w.
pub fn NewEncoder<W: ByteSink>(w: W) -> Encoder<W> {
    Encoder { w, prefix: String::new(), indent: String::new() }
}

impl<W: ByteSink> Encoder<W> {
    pub fn Indent(&mut self, prefix: &str, indent: &str) {
        self.prefix = prefix.to_string();
        self.indent = indent.to_string();
    }

    /// Encode writes the XML encoding of v to the stream.
    pub fn Encode<T: serde::Serialize + ?Sized>(&mut self, v: &T) -> Result<()> {
        let b = Marshal(v)?;
        self.w.sink_write(&b)
    }

    pub fn Flush(&mut self) -> Result<()> {
        Ok(())
    }

    pub fn Close(&mut self) -> Result<()> {
        Ok(())
    }
}
