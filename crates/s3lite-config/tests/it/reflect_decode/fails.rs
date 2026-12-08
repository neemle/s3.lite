use serde::de;
use serde::de::Visitor;
use std::fmt;

/// An integer visitor that fails with its own message (not serde's "invalid value").
pub(super) struct Fails;

impl<'de> Visitor<'de> for Fails {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a number")
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Err(E::custom("the visitor refused the number"))
    }
}
