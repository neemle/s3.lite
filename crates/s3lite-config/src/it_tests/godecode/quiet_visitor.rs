use serde::de::{MapAccess, Visitor};
use std::fmt;
use crate::it_tests::godecode::quiet::Quiet;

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
