//! JSON decoding of Policy, BucketPolicy and their parts the way Go's encoding/json does it: case-insensitive
//! field names, null values, the first error reported while decoding goes on, the lenient StringSet and the custom
//! unmarshalers (see gojson.rs for the Go version this follows).

mod jr;
mod document_decoder;
mod node_policy;
mod constants;
mod policy_impls;
mod bucket_policy_impls;
mod statement_impls;
mod action_set_impls;
mod resource_set_impls;
mod resource_impls;
mod principal_impls;
mod effect_impls;

pub(super) use document_decoder::DocumentDecoder;
pub(super) use node_policy::{bucket_policy_from_json, bucket_policy_from_node, policy_from_json, policy_from_node};
pub(crate) use node_policy::decode_raw;

use jr::{JR};
use node_policy::{actionset_from_node, decode_principal, raw_text, resourceset_from_node};
use constants::{BP_STATEMENT_FIELDS, POLICY_FIELDS, STATEMENT_FIELDS};
