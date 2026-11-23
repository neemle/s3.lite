use crate::internal::bucket::lifecycle::error::XmlStartElement;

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
