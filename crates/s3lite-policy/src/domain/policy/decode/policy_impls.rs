use crate::domain::policy::policy::Policy;
use serde::de::Deserializer;
use crate::domain::policy::decode::node_policy::{policy_from_json, raw_text};

impl<'de> serde::Deserialize<'de> for Policy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Policy, D::Error> {
        raw_text(deserializer).and_then(|data| policy_from_json(&data).map_err(serde::de::Error::custom))
    }
}
