//! Policy and Args: evaluation, merging and parsing of IAM policies (policy.go).

mod constants;
mod args;
mod claims_lookup;
mod policies_parse;
mod policy;
mod decision;
mod default_policy;

pub use constants::{DEFAULT_POLICIES, DEFAULT_VERSION, POLICY_NAME, SESSION_POLICY_NAME};
pub use args::Args;
pub use claims_lookup::ClaimsLookup;
pub use policies_parse::{
    get_policies_from_claims, get_values_from_claims, merge_all_policies, parse_config,
    parse_config_strict,
};
pub(super) use policies_parse::{object_document, read_all, trim_space};
pub use policy::Policy;
pub use decision::Decision;
pub use default_policy::DefaultPolicy;
pub use crate::domain::policy::policy::Decision::*;
