use crate::domain::policy::condition;
use crate::domain::policy::actionset::ActionSet;
use crate::domain::policy::bucket_policy::{BPStatement, BucketPolicy};
use crate::domain::policy::gojson::{Dec, JsonErr, K, Node, field_index, go_quote, sprint_node, unmarshal_node};
use crate::domain::policy::policy::Policy;
use crate::domain::policy::principal::{Principal, new_principal};
use crate::domain::policy::resource::{Resource, ResourceSet, parse_resource};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::{Action, Effect, ID, intern};
use serde::Deserialize;
use crate::domain::kernel::set;
use serde::de::Deserializer;
use crate::domain::policy::decode::node_policy::{bucket_policy_from_json, raw_text};

impl<'de> serde::Deserialize<'de> for BucketPolicy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<BucketPolicy, D::Error> {
        raw_text(deserializer).and_then(|data| bucket_policy_from_json(&data).map_err(serde::de::Error::custom))
    }
}
