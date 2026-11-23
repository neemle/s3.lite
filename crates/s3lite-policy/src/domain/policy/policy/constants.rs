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
use crate::domain::policy::policy::default_policy::DefaultPolicy;

/// DefaultVersion - default policy version as per AWS S3 specification.
pub const DEFAULT_VERSION: &str = "2012-10-17";

/// PolicyName - claim name of the policy name(s) attached to an identity.
pub const POLICY_NAME: &str = "policy";

/// SessionPolicyName - claim name of the (base64 encoded) session policy.
pub const SESSION_POLICY_NAME: &str = "sessionPolicy";

/// DefaultPolicies - list of canned policies available in s3.lite.
pub static DEFAULT_POLICIES: std::sync::LazyLock<Vec<DefaultPolicy>> = std::sync::LazyLock::new(default_policies);
