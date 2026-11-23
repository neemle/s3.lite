use crate::domain::policy::types::{Effect, intern};
use serde::de::Deserializer;

impl<'de> serde::Deserialize<'de> for Effect {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Effect, D::Error> {
        String::deserialize(deserializer).map(|text| Effect(intern(&text)))
    }
}
