use serde::{Deserialize, Serialize};

pub(super) struct Unserializable;

impl Default for Unserializable {
    fn default() -> Self {
        Unserializable
    }
}

impl Serialize for Unserializable {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("cannot be written"))
    }
}

impl<'de> Deserialize<'de> for Unserializable {
    fn deserialize<D: serde::Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Ok(Unserializable)
    }
}

impl Clone for Unserializable {
    fn clone(&self) -> Self {
        Unserializable
    }
}
