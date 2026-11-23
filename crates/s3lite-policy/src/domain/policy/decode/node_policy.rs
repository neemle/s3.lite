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
use crate::domain::policy::decode::jr::JR;
use crate::domain::policy::decode::document_decoder::DocumentDecoder;

/// stringset_from_node - set.StringSet.UnmarshalJSON: an array of anything or a single value, every element
/// printed with %v; it never fails.
fn stringset_from_node(node: &Node) -> Vec<String> {
    let mut texts: Vec<String> = match &node.k {
        K::Null => Vec::new(),
        K::Arr(elems) => elems.iter().map(sprint_node).collect(),
        _ => vec![sprint_node(node)],
    };
    texts.sort();
    texts.dedup();
    texts
}

pub(super) fn actionset_from_node(node: &Node) -> ActionSet {
    ActionSet(stringset_from_node(node).iter().map(|name| Action(intern(name))).collect())
}

pub(super) fn resourceset_from_node(node: &Node) -> JR<ResourceSet> {
    let mut rs = ResourceSet::default();
    for name in stringset_from_node(node) {
        // strings are unique here (stringset_from_node) and every resource prints as exactly one string, so a
        // resource cannot repeat
        rs.add_entry(parse_resource(&name).map_err(|error| JsonErr::msg(error.to_string()))?);
    }
    Ok(rs)
}

/// decode_principal - Principal.UnmarshalJSON.
pub(super) fn decode_principal(node: &Node) -> JR<Principal> {
    if let K::Obj(entries) = &node.k {
        let mut errors = Dec::new("subPrincipal", true);
        let mut principal = Principal::default();
        DocumentDecoder::new(&mut errors, &[]).object(entries, &["AWS"], |_, _, value| {
            principal.aws = set::create_string_set(stringset_from_node(value));
        });
        return errors.finish(principal);
    }
    let text = match &node.k {
        K::Str(text) => text.clone(),
        K::Null => String::new(),
        _ => return Err(JsonErr::type_err(node.kind(), "string")),
    };
    if text != "*" {
        return Err(JsonErr::msg(format!("invalid principal '{}'", text)));
    }
    Ok(new_principal("*"))
}

/// policy_from_node - Policy.UnmarshalJSON on the value `node`: decode, then drop duplicate statements.
pub(in super::super) fn policy_from_node(node: &Node, data: &[u8]) -> std::result::Result<Policy, String> {
    let mut errors = Dec::new("subPolicy", false);
    let decoded = DocumentDecoder::new(&mut errors, data).policy(node);
    let mut decoded = errors.finish(decoded).map_err(|error| error.text())?;
    decoded.remove_duplicate_statements();
    Ok(decoded)
}

/// policy_from_json - json.Unmarshal(data, &policy).
pub(in super::super) fn policy_from_json(data: &[u8]) -> std::result::Result<Policy, String> {
    let node = unmarshal_node(data)?;
    policy_from_node(&node, data)
}

/// bucket_policy_from_node - BucketPolicy.UnmarshalJSON: decode, validate, drop duplicate statements.
pub(in super::super) fn bucket_policy_from_node(node: &Node, data: &[u8]) -> std::result::Result<BucketPolicy, String> {
    let mut errors = Dec::new("subPolicy", false);
    let decoded = DocumentDecoder::new(&mut errors, data).bucket_policy(node);
    let mut decoded = errors.finish(decoded).map_err(|error| error.text())?;
    decoded.is_valid().map_err(|error| error.to_string())?;
    decoded.remove_duplicate_statements();
    Ok(decoded)
}

/// bucket_policy_from_json - json.Unmarshal(data, &bucketPolicy).
pub(in super::super) fn bucket_policy_from_json(data: &[u8]) -> std::result::Result<BucketPolicy, String> {
    let node = unmarshal_node(data)?;
    bucket_policy_from_node(&node, data)
}

/// raw_text - reads the next JSON value of a serde_json deserializer as raw text.
pub(super) fn raw_text<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<u8>, D::Error> {
    Box::<serde_json::value::RawValue>::deserialize(deserializer).map(|raw| raw.get().as_bytes().to_vec())
}

/// decode_raw - the next JSON value of a serde_json deserializer, scanned like Go does it and handed to `decode`
/// (with the node and the raw text); every failure is a custom error of the deserializer.
pub(crate) fn decode_raw<'de, D: Deserializer<'de>, T>(
    deserializer: D,
    decode: impl FnOnce(&Node, &[u8]) -> std::result::Result<T, String>,
) -> std::result::Result<T, D::Error> {
    raw_text(deserializer)
        .and_then(|data| unmarshal_node(&data).and_then(|node| decode(&node, &data)).map_err(serde::de::Error::custom))
}
