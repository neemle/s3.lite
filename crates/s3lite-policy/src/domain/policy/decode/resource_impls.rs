use crate::domain::policy::resource::{Resource, parse_resource};
use serde::de::Deserializer;

impl<'de> serde::Deserialize<'de> for Resource {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Resource, D::Error> {
        String::deserialize(deserializer).and_then(|text| parse_resource(&text).map_err(serde::de::Error::custom))
    }
}
