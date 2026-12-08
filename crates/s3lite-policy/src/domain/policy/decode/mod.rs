//! JSON decoding of Policy, BucketPolicy and their parts the way encoding/json does it: case-insensitive field
//! names, null values, the first error reported while decoding goes on, the lenient StringSet and the custom
//! unmarshalers (see wire_json.rs for the reference version this follows).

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
pub(super) use node_policy::{bucket_policy_from_json, policy_from_json, policy_from_node};
pub(crate) use node_policy::decode_raw;

