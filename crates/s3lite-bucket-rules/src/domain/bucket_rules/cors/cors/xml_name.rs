use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};

/// encoding/xml.Name
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XmlName {
    pub space: String,
    pub local: String,
}
