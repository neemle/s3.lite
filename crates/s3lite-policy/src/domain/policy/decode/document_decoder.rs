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
use crate::domain::policy::decode::node_policy::{actionset_from_node, decode_principal, resourceset_from_node};
use crate::domain::policy::decode::constants::{BP_STATEMENT_FIELDS, POLICY_FIELDS, STATEMENT_FIELDS};

/// DocumentDecoder - one decoder run over a JSON document: the error state of the run (`Dec`) and the bytes of the
/// document, from which the condition decoders read the raw text of a member.
pub(in super::super) struct DocumentDecoder<'a> {
    pub(super) errors: &'a mut Dec,
    pub(super) data: &'a [u8],
}

impl<'a> DocumentDecoder<'a> {
pub(crate) fn new(errors: &'a mut Dec, data: &'a [u8]) -> Self {
        DocumentDecoder { errors, data }
    }

/// object - walks the members of an object into the fields `names` of a struct; `f` decodes one field.
    pub(super) fn object<F>(&mut self, entries: &[(String, Node)], names: &[&'static str], mut f: F)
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
    pub(crate) fn policy(&mut self, node: &Node) -> Policy {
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
    pub(crate) fn bucket_policy(&mut self, node: &Node) -> BucketPolicy {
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
