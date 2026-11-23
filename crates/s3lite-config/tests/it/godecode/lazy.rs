use crate::common::scratch;
use s3lite_config::pkg::quick;
use serde::{Deserialize, Serialize, de};
use serde::de::{DeserializeOwned, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

/// A visitor that never looks at a sequence: the probe cannot learn an element type.
pub(super) struct Lazy;

impl<'de> Visitor<'de> for Lazy {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a sequence")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, _: A) -> Result<(), A::Error> {
        Ok(())
    }
}
