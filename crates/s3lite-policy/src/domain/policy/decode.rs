//! JSON decoding of Policy, BucketPolicy and their parts the way Go's encoding/json does it: case-insensitive
//! field names, null values, the first error reported while decoding goes on, the lenient StringSet and the custom
//! unmarshalers (see gojson.rs for the Go version this follows).
use crate::domain::policy::Action;
use crate::domain::policy::{bucket_policy, condition, decode, policy, principal, statement};
use crate::domain::policy::actionset::ActionSet;
use crate::domain::policy::bucket_policy::{BPStatement, BucketPolicy};
use crate::domain::policy::gojson::{Dec, JsonErr, K, Node, field_index, go_quote, sprint_node, unmarshal_node};
use crate::domain::policy::policy::Policy;
use crate::domain::policy::principal::{Principal, new_principal};
use crate::domain::policy::resource::{Resource, ResourceSet, parse_resource};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::{Effect, ID, intern};
use serde::Deserialize;
use base64::Engine as _;
use std::fmt::Write as _;
use crate::domain::kernel::set;
use serde::de::Deserializer;

type JR<T> = std::result::Result<T, JsonErr>;

/// DocumentDecoder - one decoder run over a JSON document: the error state of the run (`Dec`) and the bytes of the
/// document, from which the condition decoders read the raw text of a member.
pub(super) struct DocumentDecoder<'a> {
    errors: &'a mut Dec,
    data: &'a [u8],
}

impl<'a> DocumentDecoder<'a> {
    pub(super) fn new(errors: &'a mut Dec, data: &'a [u8]) -> Self {
        DocumentDecoder { errors, data }
    }

    /// object - walks the members of an object into the fields `names` of a struct; `f` decodes one field.
    fn object<F>(&mut self, entries: &[(String, Node)], names: &[&'static str], mut f: F)
    where
        F: FnMut(&mut Self, usize, &Node),
    {
        for (k, value) in entries {
            let Some(i) = field_index(names, k) else {
                self.unknown_field(k);
                continue;
            };
            self.errors.push(k);
            f(self, i, value);
            self.errors.pop();
        }
    }

    /// unknown_field - a member the struct has no field for: an error only when unknown fields are disallowed.
    fn unknown_field(&mut self, name: &str) {
        if self.errors.disallow {
            self.errors.fail(JsonErr::msg(format!("json: unknown field {}", go_quote(name))));
        }
    }

    /// string_field - a string-kind field: null leaves the value, a non-string is a type error.
    fn string_field(&mut self, node: &Node, ty: &str) -> Option<String> {
        match &node.k {
            K::Str(text) => Some(text.clone()),
            K::Null => None,
            _ => {
                self.errors.type_err(node.kind(), ty);
                None
            }
        }
    }

    /// method_result - the outcome of a custom unmarshaler: an error is recorded, decoding goes on.
    fn method_result<T: Default>(&mut self, outcome: JR<T>) -> T {
        outcome.unwrap_or_else(|error| {
            self.errors.fail(error);
            T::default()
        })
    }

    /// slice - a slice field: null is nil, an array decodes every element, anything else is a type error.
    fn slice<T>(&mut self, node: &Node, ty: &str, mut element: impl FnMut(&mut Self, &Node) -> T) -> Vec<T> {
        match &node.k {
            K::Null => Vec::new(),
            K::Arr(elems) => elems
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    self.errors.push(&i.to_string());
                    let decoded = element(self, item);
                    self.errors.pop();
                    decoded
                })
                .collect(),
            _ => {
                self.errors.type_err(node.kind(), ty);
                Vec::new()
            }
        }
    }

    /// head - the ID and Version members shared by Policy and BucketPolicy.
    fn head(&mut self, id: &mut ID, version: &mut String, i: usize, node: &Node) -> bool {
        match i {
            0 => *id = self.string_field(node, "policy.ID").map_or_else(|| id.clone(), ID),
            1 => *version = self.string_field(node, "string").unwrap_or_else(|| version.clone()),
            _ => return false,
        }
        true
    }

    /// statement_field - one member of a Statement object.
    fn statement_field(&mut self, state: &mut Statement, i: usize, node: &Node) {
        match i {
            0 => state.sid = self.string_field(node, "policy.ID").map_or_else(|| state.sid.clone(), ID),
            1 => state.effect = self.string_field(node, "policy.Effect").map_or(state.effect, |text| Effect(intern(&text))),
            2 => state.actions = actionset_from_node(node),
            3 => state.not_actions = actionset_from_node(node),
            4 => state.resources = self.method_result(resourceset_from_node(node)),
            5 => state.not_resources = self.method_result(resourceset_from_node(node)),
            _ => state.conditions = self.method_result(condition::functions_from_node(node, self.data)),
        }
    }

    /// statement - decoding into a Statement struct.
    pub(super) fn statement(&mut self, node: &Node) -> Statement {
        let mut state = Statement::default();
        match &node.k {
            K::Null => {}
            K::Obj(entries) => self.object(entries, &STATEMENT_FIELDS, |decoder, i, value| decoder.statement_field(&mut state, i, value)),
            _ => self.errors.type_err(node.kind(), "policy.Statement"),
        }
        state
    }

    /// policy - decoding into the subPolicy struct of Policy.UnmarshalJSON / ParseConfigStrict.
    pub(super) fn policy(&mut self, node: &Node) -> Policy {
        let mut policy = Policy::default();
        match &node.k {
            K::Null => {}
            K::Obj(entries) => self.object(entries, &POLICY_FIELDS, |decoder, i, value| {
                if !decoder.head(&mut policy.id, &mut policy.version, i, value) {
                    policy.statements = decoder.slice(value, "[]policy.Statement", |inner, element| inner.statement(element));
                }
            }),
            _ => self.errors.type_err(node.kind(), "policy.subPolicy"),
        }
        policy
    }

    fn bucket_statement_field(&mut self, state: &mut BPStatement, i: usize, node: &Node) {
        match i {
            0 => state.sid = self.string_field(node, "policy.ID").map_or_else(|| state.sid.clone(), ID),
            1 => state.effect = self.string_field(node, "policy.Effect").map_or(state.effect, |text| Effect(intern(&text))),
            2 => state.principal = self.method_result(decode_principal(node)),
            3 => state.actions = actionset_from_node(node),
            4 => state.not_actions = actionset_from_node(node),
            5 => state.resources = self.method_result(resourceset_from_node(node)),
            6 => state.not_resources = self.method_result(resourceset_from_node(node)),
            _ => state.conditions = self.method_result(condition::functions_from_node(node, self.data)),
        }
    }

    fn bucket_statement(&mut self, node: &Node) -> BPStatement {
        let mut state = BPStatement::default();
        match &node.k {
            K::Null => {}
            K::Obj(entries) => {
                self.object(entries, &BP_STATEMENT_FIELDS, |decoder, i, value| decoder.bucket_statement_field(&mut state, i, value))
            }
            _ => self.errors.type_err(node.kind(), "policy.BPStatement"),
        }
        state
    }

    /// bucket_policy - decoding into the subPolicy struct of BucketPolicy.
    pub(super) fn bucket_policy(&mut self, node: &Node) -> BucketPolicy {
        let mut policy = BucketPolicy::default();
        match &node.k {
            K::Null => {}
            K::Obj(entries) => self.object(entries, &POLICY_FIELDS, |decoder, i, value| {
                if !decoder.head(&mut policy.id, &mut policy.version, i, value) {
                    policy.statements = decoder.slice(value, "[]policy.BPStatement", |inner, element| inner.bucket_statement(element));
                }
            }),
            _ => self.errors.type_err(node.kind(), "policy.subPolicy"),
        }
        policy
    }
}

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

fn actionset_from_node(node: &Node) -> ActionSet {
    ActionSet(stringset_from_node(node).iter().map(|name| Action(intern(name))).collect())
}

fn resourceset_from_node(node: &Node) -> JR<ResourceSet> {
    let mut rs = ResourceSet::default();
    for name in stringset_from_node(node) {
        // strings are unique here (stringset_from_node) and every resource prints as exactly one string, so a
        // resource cannot repeat
        rs.add_entry(parse_resource(&name).map_err(|error| JsonErr::msg(error.to_string()))?);
    }
    Ok(rs)
}

/// decode_principal - Principal.UnmarshalJSON.
fn decode_principal(node: &Node) -> JR<Principal> {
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

const STATEMENT_FIELDS: [&str; 7] = ["Sid", "Effect", "Action", "NotAction", "Resource", "NotResource", "Condition"];
const POLICY_FIELDS: [&str; 3] = ["ID", "Version", "Statement"];
const BP_STATEMENT_FIELDS: [&str; 8] = ["Sid", "Effect", "Principal", "Action", "NotAction", "Resource", "NotResource", "Condition"];

/// policy_from_node - Policy.UnmarshalJSON on the value `node`: decode, then drop duplicate statements.
pub(super) fn policy_from_node(node: &Node, data: &[u8]) -> std::result::Result<Policy, String> {
    let mut errors = Dec::new("subPolicy", false);
    let decoded = DocumentDecoder::new(&mut errors, data).policy(node);
    let mut decoded = errors.finish(decoded).map_err(|error| error.text())?;
    decoded.remove_duplicate_statements();
    Ok(decoded)
}

/// policy_from_json - json.Unmarshal(data, &policy).
pub(super) fn policy_from_json(data: &[u8]) -> std::result::Result<Policy, String> {
    let node = unmarshal_node(data)?;
    policy_from_node(&node, data)
}

/// bucket_policy_from_node - BucketPolicy.UnmarshalJSON: decode, validate, drop duplicate statements.
pub(super) fn bucket_policy_from_node(node: &Node, data: &[u8]) -> std::result::Result<BucketPolicy, String> {
    let mut errors = Dec::new("subPolicy", false);
    let decoded = DocumentDecoder::new(&mut errors, data).bucket_policy(node);
    let mut decoded = errors.finish(decoded).map_err(|error| error.text())?;
    decoded.is_valid().map_err(|error| error.to_string())?;
    decoded.remove_duplicate_statements();
    Ok(decoded)
}

/// bucket_policy_from_json - json.Unmarshal(data, &bucketPolicy).
pub(super) fn bucket_policy_from_json(data: &[u8]) -> std::result::Result<BucketPolicy, String> {
    let node = unmarshal_node(data)?;
    bucket_policy_from_node(&node, data)
}

/// raw_text - reads the next JSON value of a serde_json deserializer as raw text.
fn raw_text<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Vec<u8>, D::Error> {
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

impl<'de> serde::Deserialize<'de> for Policy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Policy, D::Error> {
        raw_text(deserializer).and_then(|data| policy_from_json(&data).map_err(serde::de::Error::custom))
    }
}

impl<'de> serde::Deserialize<'de> for BucketPolicy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<BucketPolicy, D::Error> {
        raw_text(deserializer).and_then(|data| bucket_policy_from_json(&data).map_err(serde::de::Error::custom))
    }
}

impl<'de> serde::Deserialize<'de> for Statement {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Statement, D::Error> {
        decode_raw(deserializer, |node, data| {
            let mut errors = Dec::new("Statement", false);
            let state = DocumentDecoder::new(&mut errors, data).statement(node);
            errors.finish(state).map_err(|error| error.text())
        })
    }
}

impl<'de> serde::Deserialize<'de> for ActionSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<ActionSet, D::Error> {
        decode_raw(deserializer, |node, _| Ok(actionset_from_node(node)))
    }
}

impl<'de> serde::Deserialize<'de> for ResourceSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<ResourceSet, D::Error> {
        decode_raw(deserializer, |node, _| resourceset_from_node(node).map_err(|error| error.text()))
    }
}

impl<'de> serde::Deserialize<'de> for Resource {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Resource, D::Error> {
        String::deserialize(deserializer).and_then(|text| parse_resource(&text).map_err(serde::de::Error::custom))
    }
}

impl<'de> serde::Deserialize<'de> for Principal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Principal, D::Error> {
        decode_raw(deserializer, |node, _| decode_principal(node).map_err(|error| error.text()))
    }
}

impl<'de> serde::Deserialize<'de> for Effect {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Effect, D::Error> {
        String::deserialize(deserializer).map(|text| Effect(intern(&text)))
    }
}
