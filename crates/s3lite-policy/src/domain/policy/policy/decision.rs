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

/// Decision is an enum type representing the decision made by the policy for the given arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    NoDecision,
    AllowDecision,
    DenyDecision,
}
