use crate::domain::policy::actionset::ActionSet;
use serde::de::Deserializer;
use crate::domain::policy::decode::node_policy::{actionset_from_node, decode_raw};

impl<'de> serde::Deserialize<'de> for ActionSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<ActionSet, D::Error> {
        decode_raw(deserializer, |node, _| Ok(actionset_from_node(node)))
    }
}
