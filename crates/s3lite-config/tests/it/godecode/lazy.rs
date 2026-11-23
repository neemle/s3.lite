use serde::de::{SeqAccess, Visitor};
use std::fmt;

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
