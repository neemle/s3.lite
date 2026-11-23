use crate::domain::policy::bucket_policy::BucketPolicy;
use serde::de::Deserializer;
use crate::domain::policy::decode::node_policy::{bucket_policy_from_json, raw_text};

impl<'de> serde::Deserialize<'de> for BucketPolicy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<BucketPolicy, D::Error> {
        raw_text(deserializer).and_then(|data| bucket_policy_from_json(&data).map_err(serde::de::Error::custom))
    }
}
