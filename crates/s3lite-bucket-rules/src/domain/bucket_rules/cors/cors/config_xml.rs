use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};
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
