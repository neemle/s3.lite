use serde::{Deserialize, Serialize};
use serde::de::Deserializer;
use crate::it_tests::godecode::quiet_visitor::QuietVisitor;

/// A map visitor that does not read anything: the probe learns nothing about the value type.
#[derive(Serialize, Default)]
pub(super) struct Quiet;

impl<'de> Deserialize<'de> for Quiet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(QuietVisitor)
    }
}
