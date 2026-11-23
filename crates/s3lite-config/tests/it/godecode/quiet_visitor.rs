use crate::common::scratch;
use s3lite_config::pkg::quick;
use serde::{Deserialize, Serialize, de};
use serde::de::{DeserializeOwned, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use crate::godecode::quiet::Quiet;

pub(super) struct QuietVisitor;

impl<'de> Visitor<'de> for QuietVisitor {
    type Value = Quiet;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a map")
    }
    fn visit_map<A: MapAccess<'de>>(self, _: A) -> Result<Quiet, A::Error> {
        Ok(Quiet)
    }
}
