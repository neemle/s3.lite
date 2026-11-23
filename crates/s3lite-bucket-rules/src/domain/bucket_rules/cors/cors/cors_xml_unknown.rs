use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};
use crate::domain::bucket_rules::cors::cors::xml_name::XmlName;

#[derive(Debug, Clone, Default)]
pub(crate) struct CorsXMLUnknown {
    pub xml_name: XmlName,
}
