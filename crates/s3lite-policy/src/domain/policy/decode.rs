//! JSON decoding of Policy, BucketPolicy and their parts the way Go's encoding/json does it: case-insensitive
//! field names, null values, the first error reported while decoding goes on, the lenient StringSet and the custom
//! unmarshalers (see gojson.rs for the Go version this follows).
use super::*;
use crate::domain::kernel::set;
use serde::de::Deserializer;

type JR<T> = std::result::Result<T, JsonErr>;

/// decode_object - walks the members of an object into the fields `names` of a struct; `f` decodes one field.
fn decode_object<F>(dec: &mut Dec, entries: &[(String, Node)], names: &[&'static str], mut f: F)
where
    F: FnMut(&mut Dec, usize, &Node),
{
    for (k, v) in entries {
        match field_index(names, k) {
            None => {
                if dec.disallow {
                    dec.fail(JsonErr::msg(format!("json: unknown field {}", go_quote(k))));
                }
            }
            Some(i) => {
                dec.push(k);
                f(dec, i, v);
                dec.pop();
            }
        }
    }
}

/// dec_string - a string-kind field: null leaves the value, a non-string is a type error.
fn dec_string(dec: &mut Dec, node: &Node, ty: &str) -> Option<String> {
    match &node.k {
        K::Str(s) => Some(s.clone()),
        K::Null => None,
        _ => {
            dec.type_err(node.kind(), ty);
            None
        }
    }
}

/// stringset_from_node - set.StringSet.UnmarshalJSON: an array of anything or a single value, every element
/// printed with %v; it never fails.
fn stringset_from_node(node: &Node) -> Vec<String> {
    let mut v: Vec<String> = match &node.k {
        K::Null => Vec::new(),
        K::Arr(elems) => elems.iter().map(sprint_node).collect(),
        _ => vec![sprint_node(node)],
    };
    v.sort();
    v.dedup();
    v
}

fn actionset_from_node(node: &Node) -> ActionSet {
    ActionSet(stringset_from_node(node).iter().map(|s| Action(intern(s))).collect())
}

fn resourceset_from_node(node: &Node) -> JR<ResourceSet> {
    let mut rs = ResourceSet::default();
    for s in stringset_from_node(node) {
        // strings are unique here (stringset_from_node) and every resource prints as exactly one string, so a
        // resource cannot repeat
        rs.add_entry(parse_resource(&s).map_err(|e| JsonErr::msg(e.to_string()))?);
    }
    Ok(rs)
}

/// method_result - the outcome of a custom unmarshaler: an error is recorded, decoding goes on.
fn method_result<T: Default>(dec: &mut Dec, r: JR<T>) -> T {
    r.unwrap_or_else(|e| {
        dec.fail(e);
        T::default()
    })
}

/// decode_principal - Principal.UnmarshalJSON.
fn decode_principal(node: &Node) -> JR<Principal> {
    if let K::Obj(entries) = &node.k {
        let mut dec = Dec::new("subPrincipal", true);
        let mut p = Principal::default();
        decode_object(&mut dec, entries, &["AWS"], |_, _, v| {
            p.aws = set::create_string_set(stringset_from_node(v));
        });
        return dec.finish(p);
    }
    let s = match &node.k {
        K::Str(s) => s.clone(),
        K::Null => String::new(),
        _ => return Err(JsonErr::type_err(node.kind(), "string")),
    };
    if s != "*" {
        return Err(JsonErr::msg(format!("invalid principal '{}'", s)));
    }
    Ok(new_principal("*"))
}

const STATEMENT_FIELDS: [&str; 7] = ["Sid", "Effect", "Action", "NotAction", "Resource", "NotResource", "Condition"];

/// decode_statement_field - one member of a Statement object.
fn decode_statement_field(dec: &mut Dec, state: &mut Statement, i: usize, v: &Node, data: &[u8]) {
    match i {
        0 => state.sid = dec_string(dec, v, "policy.ID").map_or_else(|| state.sid.clone(), ID),
        1 => state.effect = dec_string(dec, v, "policy.Effect").map_or(state.effect, |s| Effect(intern(&s))),
        2 => state.actions = actionset_from_node(v),
        3 => state.not_actions = actionset_from_node(v),
        4 => state.resources = method_result(dec, resourceset_from_node(v)),
        5 => state.not_resources = method_result(dec, resourceset_from_node(v)),
        _ => state.conditions = method_result(dec, condition::functions_from_node(v, data)),
    }
}

/// decode_statement - decoding into a Statement struct.
fn decode_statement(dec: &mut Dec, node: &Node, data: &[u8]) -> Statement {
    let mut state = Statement::default();
    match &node.k {
        K::Null => {}
        K::Obj(entries) => decode_object(dec, entries, &STATEMENT_FIELDS, |dec, i, v| decode_statement_field(dec, &mut state, i, v, data)),
        _ => dec.type_err(node.kind(), "policy.Statement"),
    }
    state
}

/// decode_slice - a slice field: null is nil, an array decodes every element, anything else is a type error.
fn decode_slice<T>(dec: &mut Dec, node: &Node, ty: &str, mut element: impl FnMut(&mut Dec, &Node) -> T) -> Vec<T> {
    match &node.k {
        K::Null => Vec::new(),
        K::Arr(elems) => elems
            .iter()
            .enumerate()
            .map(|(i, e)| {
                dec.push(&i.to_string());
                let v = element(dec, e);
                dec.pop();
                v
            })
            .collect(),
        _ => {
            dec.type_err(node.kind(), ty);
            Vec::new()
        }
    }
}

const POLICY_FIELDS: [&str; 3] = ["ID", "Version", "Statement"];

/// decode_head - the ID and Version members shared by Policy and BucketPolicy.
fn decode_head(dec: &mut Dec, id: &mut ID, version: &mut String, i: usize, v: &Node) -> bool {
    match i {
        0 => *id = dec_string(dec, v, "policy.ID").map_or_else(|| id.clone(), ID),
        1 => *version = dec_string(dec, v, "string").unwrap_or_else(|| version.clone()),
        _ => return false,
    }
    true
}

/// decode_policy - decoding into the subPolicy struct of Policy.UnmarshalJSON / ParseConfigStrict.
pub(super) fn decode_policy(dec: &mut Dec, node: &Node, data: &[u8]) -> Policy {
    let mut p = Policy::default();
    match &node.k {
        K::Null => {}
        K::Obj(entries) => decode_object(dec, entries, &POLICY_FIELDS, |dec, i, v| {
            if !decode_head(dec, &mut p.id, &mut p.version, i, v) {
                p.statements = decode_slice(dec, v, "[]policy.Statement", |d, e| decode_statement(d, e, data));
            }
        }),
        _ => dec.type_err(node.kind(), "policy.subPolicy"),
    }
    p
}

/// policy_from_node - Policy.UnmarshalJSON on the value `node`: decode, then drop duplicate statements.
pub(super) fn policy_from_node(node: &Node, data: &[u8]) -> std::result::Result<Policy, String> {
    let mut dec = Dec::new("subPolicy", false);
    let p = decode_policy(&mut dec, node, data);
    let mut p = dec.finish(p).map_err(|e| e.text())?;
    p.remove_duplicate_statements();
    Ok(p)
}

/// policy_from_json - json.Unmarshal(data, &policy).
pub(super) fn policy_from_json(data: &[u8]) -> std::result::Result<Policy, String> {
    let node = unmarshal_node(data)?;
    policy_from_node(&node, data)
}

const BP_STATEMENT_FIELDS: [&str; 8] = ["Sid", "Effect", "Principal", "Action", "NotAction", "Resource", "NotResource", "Condition"];

fn decode_bp_statement_field(dec: &mut Dec, state: &mut BPStatement, i: usize, v: &Node, data: &[u8]) {
    match i {
        0 => state.sid = dec_string(dec, v, "policy.ID").map_or_else(|| state.sid.clone(), ID),
        1 => state.effect = dec_string(dec, v, "policy.Effect").map_or(state.effect, |s| Effect(intern(&s))),
        2 => state.principal = method_result(dec, decode_principal(v)),
        3 => state.actions = actionset_from_node(v),
        4 => state.not_actions = actionset_from_node(v),
        5 => state.resources = method_result(dec, resourceset_from_node(v)),
        6 => state.not_resources = method_result(dec, resourceset_from_node(v)),
        _ => state.conditions = method_result(dec, condition::functions_from_node(v, data)),
    }
}

fn decode_bp_statement(dec: &mut Dec, node: &Node, data: &[u8]) -> BPStatement {
    let mut state = BPStatement::default();
    match &node.k {
        K::Null => {}
        K::Obj(entries) => {
            decode_object(dec, entries, &BP_STATEMENT_FIELDS, |dec, i, v| decode_bp_statement_field(dec, &mut state, i, v, data))
        }
        _ => dec.type_err(node.kind(), "policy.BPStatement"),
    }
    state
}

/// decode_bucket_policy - decoding into the subPolicy struct of BucketPolicy.
pub(super) fn decode_bucket_policy(dec: &mut Dec, node: &Node, data: &[u8]) -> BucketPolicy {
    let mut p = BucketPolicy::default();
    match &node.k {
        K::Null => {}
        K::Obj(entries) => decode_object(dec, entries, &POLICY_FIELDS, |dec, i, v| {
            if !decode_head(dec, &mut p.id, &mut p.version, i, v) {
                p.statements = decode_slice(dec, v, "[]policy.BPStatement", |d, e| decode_bp_statement(d, e, data));
            }
        }),
        _ => dec.type_err(node.kind(), "policy.subPolicy"),
    }
    p
}

/// bucket_policy_from_node - BucketPolicy.UnmarshalJSON: decode, validate, drop duplicate statements.
pub(super) fn bucket_policy_from_node(node: &Node, data: &[u8]) -> std::result::Result<BucketPolicy, String> {
    let mut dec = Dec::new("subPolicy", false);
    let p = decode_bucket_policy(&mut dec, node, data);
    let mut p = dec.finish(p).map_err(|e| e.text())?;
    p.is_valid().map_err(|e| e.to_string())?;
    p.remove_duplicate_statements();
    Ok(p)
}

/// bucket_policy_from_json - json.Unmarshal(data, &bucketPolicy).
pub(super) fn bucket_policy_from_json(data: &[u8]) -> std::result::Result<BucketPolicy, String> {
    let node = unmarshal_node(data)?;
    bucket_policy_from_node(&node, data)
}

/// raw_text - reads the next JSON value of a serde_json deserializer as raw text.
fn raw_text<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<u8>, D::Error> {
    let raw = Box::<serde_json::value::RawValue>::deserialize(deserializer)?;
    Ok(raw.get().as_bytes().to_vec())
}

impl<'de> serde::Deserialize<'de> for Policy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Policy, D::Error> {
        let data = raw_text(deserializer)?;
        policy_from_json(&data).map_err(serde::de::Error::custom)
    }
}

impl<'de> serde::Deserialize<'de> for BucketPolicy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<BucketPolicy, D::Error> {
        let data = raw_text(deserializer)?;
        bucket_policy_from_json(&data).map_err(serde::de::Error::custom)
    }
}

impl<'de> serde::Deserialize<'de> for Statement {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Statement, D::Error> {
        let data = raw_text(deserializer)?;
        let node = unmarshal_node(&data).map_err(serde::de::Error::custom)?;
        let mut dec = Dec::new("Statement", false);
        let state = decode_statement(&mut dec, &node, &data);
        dec.finish(state).map_err(|e| serde::de::Error::custom(e.text()))
    }
}

impl<'de> serde::Deserialize<'de> for ActionSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<ActionSet, D::Error> {
        let data = raw_text(deserializer)?;
        let node = unmarshal_node(&data).map_err(serde::de::Error::custom)?;
        Ok(actionset_from_node(&node))
    }
}

impl<'de> serde::Deserialize<'de> for ResourceSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<ResourceSet, D::Error> {
        let data = raw_text(deserializer)?;
        let node = unmarshal_node(&data).map_err(serde::de::Error::custom)?;
        resourceset_from_node(&node).map_err(|e| serde::de::Error::custom(e.text()))
    }
}

impl<'de> serde::Deserialize<'de> for Resource {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Resource, D::Error> {
        let s = String::deserialize(deserializer)?;
        parse_resource(&s).map_err(|e| serde::de::Error::custom(e.to_string()))
    }
}

impl<'de> serde::Deserialize<'de> for Principal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Principal, D::Error> {
        let data = raw_text(deserializer)?;
        let node = unmarshal_node(&data).map_err(serde::de::Error::custom)?;
        decode_principal(&node).map_err(|e| serde::de::Error::custom(e.text()))
    }
}

impl<'de> serde::Deserialize<'de> for Effect {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Effect, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Effect(intern(&s)))
    }
}
