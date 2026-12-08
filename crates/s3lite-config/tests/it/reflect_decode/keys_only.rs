use serde::de::{IgnoredAny, MapAccess, Visitor};
use std::fmt;

/// A map visitor that only reads keys (the probe refuses the second key).
pub(super) struct KeysOnly;

impl<'de> Visitor<'de> for KeysOnly {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a map")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map_access: A) -> Result<(), A::Error> {
        while map_access.next_key::<IgnoredAny>()?.is_some() {}
        Ok(())
    }
}
