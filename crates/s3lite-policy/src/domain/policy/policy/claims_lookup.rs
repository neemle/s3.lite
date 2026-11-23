use crate::domain::policy::policy::Decision::*;
use anyhow::anyhow;
use crate::domain::policy::constants_gen::default_policies;
use crate::domain::policy::decode::{DocumentDecoder, policy_from_json, policy_from_node};
use crate::domain::policy::gojson::{Dec, Node, decode_first, unmarshal_node};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::{ALLOW, Action, DENY, ID, errorf};
use crate::prelude::Result;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use crate::domain::kernel::set;
use std::io::Read;

/// ClaimsLookup - read access to a claims map (HashMap or serde_json::Map).
pub trait ClaimsLookup {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value>;
}

impl ClaimsLookup for HashMap<String, serde_json::Value> {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value> {
        self.get(name)
    }
}

impl ClaimsLookup for BTreeMap<String, serde_json::Value> {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value> {
        self.get(name)
    }
}

impl ClaimsLookup for serde_json::Map<String, serde_json::Value> {
    fn lookup_claim(&self, name: &str) -> Option<&serde_json::Value> {
        self.get(name)
    }
}
