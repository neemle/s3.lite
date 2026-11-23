use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::lifecycle::error::errorf_xml::xml_escape;
use crate::internal::bucket::lifecycle::error::xml_name::XmlName;
use crate::internal::bucket::lifecycle::error::xml_start_element::XmlStartElement;
use crate::internal::bucket::lifecycle::error::xml_marshaler::XmlMarshaler;

/// encoding/xml.Encoder writing into a String.
#[derive(Default)]
pub struct XmlEncoder {
    pub buf: String,
}

impl XmlEncoder {
pub fn new() -> XmlEncoder {
        XmlEncoder { buf: String::new() }
    }

/// EncodeToken(xml.StartElement)
    pub(crate) fn encode_start(&mut self, start: &XmlStartElement) {
        self.buf.push('<');
        self.buf.push_str(&start.name.local);
        self.buf.push('>');
    }

/// EncodeToken(xml.EndElement)
    pub(crate) fn encode_end(&mut self, name: &XmlName) {
        self.buf.push_str("</");
        self.buf.push_str(&name.local);
        self.buf.push('>');
    }

/// EncodeElement(v, start) for a Marshaler
    pub(crate) fn encode_element(&mut self, marshaler: &dyn XmlMarshaler, start: XmlStartElement) {
        marshaler.marshal_xml(self, start)
    }

/// EncodeElement(<scalar>, start) with the scalar already formatted
    pub(crate) fn encode_element_text(&mut self, text: &str, start: &XmlStartElement) {
        self.encode_start(start);
        self.buf.push_str(&xml_escape(text));
        self.encode_end(&start.name)
    }
}
