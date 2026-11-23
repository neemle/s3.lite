//! PORT OF go-src/internal/bucket/lifecycle/error.go (45 lines)

#![warn(unused_must_use)]

mod error;
mod errorf_xml;
mod xml_name;
mod xml_start_element;
mod xml_token;
mod xml_unmarshaler;
mod xml_marshaler;
mod xml_document;
mod xml_decoder;
mod xml_encoder;

pub use error::Error;
pub use errorf_xml::{errorf, xml_marshal};
pub(crate) use errorf_xml::{xml_escape, xml_new_decoder, xml_start};
pub use xml_name::XmlName;
pub use xml_start_element::XmlStartElement;
pub(crate) use xml_token::XmlToken;
pub use xml_unmarshaler::XmlUnmarshaler;
pub use xml_marshaler::XmlMarshaler;
pub(crate) use xml_document::XmlDocument;
pub use xml_decoder::XmlDecoder;
pub use xml_encoder::XmlEncoder;

use errorf_xml::{end_tag_position};
