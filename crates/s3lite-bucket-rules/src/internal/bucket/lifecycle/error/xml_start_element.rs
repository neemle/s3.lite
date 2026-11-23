use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::lifecycle::error::xml_name::XmlName;

/// encoding/xml.StartElement
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmlStartElement {
    pub name: XmlName,
}
