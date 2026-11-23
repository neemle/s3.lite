//! JSON encoding of Policy, BucketPolicy and their parts like Go's json.Marshal: field order, omitempty, the
//! errors of the custom marshalers (wrapped the way encoding/json wraps them) and HTML-escaped strings.
use crate::domain::policy::condition;
use crate::domain::policy::actionset::ActionSet;
use crate::domain::policy::bucket_policy::{BPStatement, BucketPolicy};
use crate::domain::policy::gojson::{marshal_string, marshaler_err};
use crate::domain::policy::policy::Policy;
use crate::domain::policy::principal::Principal;
use crate::domain::policy::resource::{Resource, ResourceSet};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::Effect;
use serde::Serialize;
use base64::Engine as _;
use std::fmt::Write as _;
use serde::ser::Serializer;

type MR = std::result::Result<(), String>;

impl ActionSet {
    /// marshal_field - ActionSet.MarshalJSON called by the encoder (an error is wrapped).
    pub(super) fn marshal_field(&self, out: &mut String) -> MR {
        self.marshal(out).map_err(|error| marshaler_err("*policy.ActionSet", &error))
    }
}

impl ResourceSet {
    /// marshal_field - ResourceSet.MarshalJSON called by the encoder (an error is wrapped twice: the element's
    /// marshaler is called by the inner json.Marshal).
    pub(super) fn marshal_field(&self, out: &mut String) -> MR {
        let mut inner = String::new();
        self.marshal(&mut inner)
            .map_err(|error| marshaler_err("*policy.ResourceSet", &marshaler_err("*policy.Resource", &error)))?;
        out.push_str(&inner);
        Ok(())
    }
}

/// marshal_conditions - Functions.MarshalJSON called by the encoder: a value set error is wrapped by the inner
/// json.Marshal and again by the encoder.
fn marshal_conditions(f: &condition::Functions, out: &mut String) -> MR {
    f.marshal(out).map_err(|error| marshaler_err("*condition.Functions", &marshaler_err("condition.ValueSet", &error)))
}

/// Obj - the writer of one JSON object: fields are separated by commas.
struct Obj<'a> {
    out: &'a mut String,
    first: bool,
}

impl<'a> Obj<'a> {
    fn open(out: &'a mut String) -> Obj<'a> {
        out.push('{');
        Obj { out, first: true }
    }

    /// member - writes `"name":` and returns the output the value is written to.
    fn member(&mut self, name: &str) -> &mut String {
        if !self.first {
            self.out.push(',');
        }
        self.first = false;
        self.out.push('"');
        self.out.push_str(name);
        self.out.push_str("\":");
        self.out
    }

    /// string_field - a string member; `omitempty` skips an empty string.
    fn string_field(&mut self, name: &str, value: &str, omitempty: bool) {
        if !(omitempty && value.is_empty()) {
            marshal_string(value, self.member(name));
        }
    }

    fn close(self) {
        self.out.push('}');
    }
}

/// marshal_statements - the Statement member: `null` for a nil slice (an empty list in this port), else the array.
fn marshal_statements<T>(items: &[T], out: &mut String, item: impl Fn(&T, &mut String) -> MR) -> MR {
    if items.is_empty() {
        out.push_str("null");
        return Ok(());
    }
    out.push('[');
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        item(it, out)?;
    }
    out.push(']');
    Ok(())
}

impl Statement {
    pub(super) fn marshal(&self, out: &mut String) -> MR {
        let mut object = Obj::open(out);
        object.string_field("Sid", &self.sid.0, true);
        object.string_field("Effect", self.effect.0, false);
        if !self.actions.is_empty() {
            self.actions.write(object.member("Action"));
        }
        if !self.not_actions.is_empty() {
            self.not_actions.write(object.member("NotAction"));
        }
        if !self.resources.is_empty() {
            self.resources.marshal_field(object.member("Resource"))?;
        }
        if !self.not_resources.is_empty() {
            self.not_resources.marshal_field(object.member("NotResource"))?;
        }
        if !self.conditions.is_empty() {
            marshal_conditions(&self.conditions, object.member("Condition"))?;
        }
        object.close();
        Ok(())
    }
}

impl Policy {
    /// marshal - json.Marshal(Policy): ID (omitempty), Version, Statement ("null" when there are none).
    pub(super) fn marshal(&self, out: &mut String) -> MR {
        let mut object = Obj::open(out);
        object.string_field("ID", &self.id.0, true);
        object.string_field("Version", &self.version, false);
        marshal_statements(&self.statements, object.member("Statement"), super::statement::Statement::marshal)?;
        object.close();
        Ok(())
    }
}

impl BPStatement {
    pub(super) fn marshal(&self, out: &mut String) -> MR {
        let mut object = Obj::open(out);
        object.string_field("Sid", &self.sid.0, true);
        object.string_field("Effect", self.effect.0, false);
        self.principal.marshal(object.member("Principal")).map_err(|error| marshaler_err("*policy.Principal", &error))?;
        self.actions.marshal_field(object.member("Action"))?;
        if !self.not_actions.is_empty() {
            self.not_actions.write(object.member("NotAction"));
        }
        self.resources.marshal_field(object.member("Resource"))?;
        if !self.not_resources.is_empty() {
            self.not_resources.marshal_field(object.member("NotResource"))?;
        }
        if !self.conditions.is_empty() {
            marshal_conditions(&self.conditions, object.member("Condition"))?;
        }
        object.close();
        Ok(())
    }
}

impl BucketPolicy {
    /// marshal - BucketPolicy.MarshalJSON: validates first, then encodes ID (omitempty), Version, Statement.
    pub(super) fn marshal(&self, out: &mut String) -> MR {
        self.is_valid().map_err(|error| marshaler_err("*policy.BucketPolicy", &error.to_string()))?;
        self.marshal_body(out).map_err(|error| marshaler_err("*policy.BucketPolicy", &error))
    }

    fn marshal_body(&self, out: &mut String) -> MR {
        let mut object = Obj::open(out);
        object.string_field("ID", &self.id.0, true);
        object.string_field("Version", &self.version, false);
        marshal_statements(&self.statements, object.member("Statement"), super::bucket_policy::BPStatement::marshal)?;
        object.close();
        Ok(())
    }
}

/// serialize_with - encodes a value with `f` and emits the text through a serde_json serializer.
pub(super) fn serialize_with<S: Serializer>(serializer: S, f: impl FnOnce(&mut String) -> MR) -> std::result::Result<S::Ok, S::Error> {
    let mut text = String::new();
    f(&mut text)
        .map_err(serde::ser::Error::custom)
        .and_then(|()| serde_json::value::RawValue::from_string(text).map_err(serde::ser::Error::custom))
        .and_then(|raw| serde::Serialize::serialize(&raw, serializer))
}

macro_rules! serialize_by_marshal {
    ($($t:ty),*) => {
        $(impl serde::Serialize for $t {
            fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
                serialize_with(serializer, |target| self.marshal(target))
            }
        })*
    };
}

serialize_by_marshal!(Policy, BucketPolicy, Statement, BPStatement, ActionSet, ResourceSet, Resource, Principal);

impl serde::Serialize for Effect {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}
