use crate::domain::bucket_rules::cors::cors::XmlName;
use crate::domain::bucket_rules::cors::cors::CorsXMLUnknown;
use crate::domain::bucket_rules::cors::cors::RuleXML;

#[derive(Debug, Clone, Default)]
pub(crate) struct ConfigXML {
    pub xml_name: XmlName,            // `xml:"CORSConfiguration"`
    pub(crate) cors_rules: Vec<RuleXML>,      // `xml:"CORSRule"`
    pub text: String,                 // `xml:",chardata"`
    pub(crate) unknown: Vec<CorsXMLUnknown>, // `xml:",any"`
}
