use crate::common::scratch;
use s3lite_config::pkg::quick;
use serde::{Deserialize, Serialize, de};
use serde::de::{DeserializeOwned, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use crate::godecode::quiet_visitor::QuietVisitor;

/// A map visitor that does not read anything: the probe learns nothing about the value type.
#[derive(Serialize, Default)]
pub(super) struct Quiet;

impl<'de> Deserialize<'de> for Quiet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(QuietVisitor)
    }
}
