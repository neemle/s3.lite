use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::lifecycle::error::xml_start_element::XmlStartElement;

/// encoding/xml.Token
#[derive(Debug, Clone)]
pub(crate) enum XmlToken {
    StartElement(XmlStartElement),
    EndElement,
    CharData(String),
    Comment,
    ProcInst,
    Directive,
}
