use crate::domain::policy::resource::ResourceSet;
use serde::de::Deserializer;
use crate::domain::policy::decode::node_policy::{decode_raw, resourceset_from_node};

impl<'de> serde::Deserialize<'de> for ResourceSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<ResourceSet, D::Error> {
        decode_raw(deserializer, |node, _| resourceset_from_node(node).map_err(|error| error.text()))
    }
}
