use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::lifecycle::error::xml_start_element::XmlStartElement;
use crate::internal::bucket::lifecycle::error::xml_encoder::XmlEncoder;

/// encoding/xml.Marshaler (and, for plain types, the reflection based encoding)
pub trait XmlMarshaler {
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement);
}

impl XmlMarshaler for String {
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        encoder.encode_element_text(self, &start)
    }
}

impl XmlMarshaler for i64 {
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        encoder.encode_element_text(&self.to_string(), &start)
    }
}

impl XmlMarshaler for isize {
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        encoder.encode_element_text(&self.to_string(), &start)
    }
}

impl XmlMarshaler for bool {
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start: XmlStartElement) {
        encoder.encode_element_text(&self.to_string(), &start)
    }
}
