use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};

// ---- minimal element tree used to emulate encoding/xml's Decode into the structs above ----
pub(super) struct XElem {
    pub(super) name: String,
    pub(super) text: String,
    pub(super) children: Vec<XElem>,
}

impl XElem {
pub(super) fn leaf(name: String) -> XElem {
        XElem {
            name,
            text: String::new(),
            children: Vec::new(),
        }
    }
}
