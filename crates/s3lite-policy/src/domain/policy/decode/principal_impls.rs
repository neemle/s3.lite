use crate::domain::policy::principal::Principal;
use serde::de::Deserializer;
use crate::domain::policy::decode::node_policy::{decode_principal, decode_raw};

impl<'de> serde::Deserialize<'de> for Principal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Principal, D::Error> {
        decode_raw(deserializer, |node, _| decode_principal(node).map_err(|error| error.text()))
    }
}
