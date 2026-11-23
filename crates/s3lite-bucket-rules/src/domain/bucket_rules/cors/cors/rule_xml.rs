use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};
use crate::domain::bucket_rules::cors::cors::cors_xml_unknown::CorsXMLUnknown;
use crate::domain::bucket_rules::cors::cors::cors_xml_value::CorsXMLValue;

#[derive(Debug, Clone, Default)]
pub(crate) struct RuleXML {
    pub id: Vec<CorsXMLValue>,             // `xml:"ID"`
    pub allowed_headers: Vec<CorsXMLValue>, // `xml:"AllowedHeader"`
    pub allowed_methods: Vec<CorsXMLValue>, // `xml:"AllowedMethod"`
    pub allowed_origins: Vec<CorsXMLValue>, // `xml:"AllowedOrigin"`
    pub expose_headers: Vec<CorsXMLValue>,  // `xml:"ExposeHeader"`
    pub max_age_seconds: Vec<CorsXMLValue>,  // `xml:"MaxAgeSeconds"`
    pub text: String,                      // `xml:",chardata"`
    pub unknown: Vec<CorsXMLUnknown>,      // `xml:",any"`
}
