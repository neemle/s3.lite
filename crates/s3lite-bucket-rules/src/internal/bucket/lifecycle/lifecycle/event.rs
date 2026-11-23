use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_marshal, xml_new_decoder, xml_start,
};
use crate::internal::bucket::lifecycle::rule::{DISABLED, Rule};
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use crate::internal::bucket::object::lock;
use crate::internal::bucket::replication;
use chrono::{TimeZone, Utc};
use crate::internal::bucket::lifecycle::lifecycle::lifecycle_event::zero_time;
use crate::internal::bucket::lifecycle::lifecycle::constants::NONE_ACTION;
use crate::internal::bucket::lifecycle::lifecycle::action::Action;

/// Event contains a lifecycle action with associated info
#[derive(Debug, Clone)]
pub struct Event {
    pub action: Action,
    pub rule_id: String,
    pub due: Timestamp,
    pub noncurrent_days: isize,
    pub newer_noncurrent_versions: isize,
    pub storage_class: String,
}

impl Default for Event {
    fn default() -> Self {
        Event {
            action: NONE_ACTION,
            rule_id: String::new(),
            due: zero_time(),
            noncurrent_days: 0,
            newer_noncurrent_versions: 0,
            storage_class: String::new(),
        }
    }
}
