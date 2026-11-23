use crate::internal::bucket::lifecycle::error::XmlName;

/// encoding/xml.StartElement
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmlStartElement {
    pub name: XmlName,
}
