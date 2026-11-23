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

impl<'de> serde::Deserialize<'de> for Resource {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Resource, D::Error> {
        String::deserialize(deserializer).and_then(|text| parse_resource(&text).map_err(serde::de::Error::custom))
    }
}
