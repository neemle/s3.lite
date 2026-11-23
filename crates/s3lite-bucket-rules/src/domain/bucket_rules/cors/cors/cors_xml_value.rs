use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};
use crate::domain::bucket_rules::cors::cors::cors_xml_unknown::CorsXMLUnknown;

#[derive(Debug, Clone, Default)]
pub(crate) struct CorsXMLValue {
    pub text: String,                 // `xml:",chardata"`
    pub unknown: Vec<CorsXMLUnknown>, // `xml:",any"`
}
