
/// A value that serializes to a text with a character the reference escapes, or refuses to.
pub(super) struct Flaky {
    pub(super) refuses: bool,
}

impl serde::Serialize for Flaky {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.refuses {
            return Err(serde::ser::Error::custom("no way"));
        }
        serializer.serialize_str("a<b")
    }
}
