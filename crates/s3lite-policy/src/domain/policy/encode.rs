//! JSON encoding of Policy, BucketPolicy and their parts like Go's json.Marshal: field order, omitempty, the
//! errors of the custom marshalers (wrapped the way encoding/json wraps them) and HTML-escaped strings.
use super::*;
use serde::ser::Serializer;

type MR = std::result::Result<(), String>;

impl ActionSet {
    /// marshal_field - ActionSet.MarshalJSON called by the encoder (an error is wrapped).
    pub(super) fn marshal_field(&self, out: &mut String) -> MR {
        self.marshal(out).map_err(|e| marshaler_err("*policy.ActionSet", &e))
    }
}

impl ResourceSet {
    /// marshal_field - ResourceSet.MarshalJSON called by the encoder (an error is wrapped twice: the element's
    /// marshaler is called by the inner json.Marshal).
    pub(super) fn marshal_field(&self, out: &mut String) -> MR {
        let mut inner = String::new();
        self.marshal(&mut inner)
            .map_err(|e| marshaler_err("*policy.ResourceSet", &marshaler_err("*policy.Resource", &e)))?;
        out.push_str(&inner);
        Ok(())
    }
}

/// marshal_conditions - Functions.MarshalJSON called by the encoder: a value set error is wrapped by the inner
/// json.Marshal and again by the encoder.
fn marshal_conditions(f: &condition::Functions, out: &mut String) -> MR {
    f.marshal(out).map_err(|e| marshaler_err("*condition.Functions", &marshaler_err("condition.ValueSet", &e)))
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

    /// field - writes `"name":` and lets `f` write the value.
    fn field(&mut self, name: &str, f: impl FnOnce(&mut String) -> MR) -> MR {
        if !self.first {
            self.out.push(',');
        }
        self.first = false;
        self.out.push('"');
        self.out.push_str(name);
        self.out.push_str("\":");
        f(self.out)
    }

    /// string_field - a string member; `omitempty` skips an empty string.
    fn string_field(&mut self, name: &str, value: &str, omitempty: bool) -> MR {
        if omitempty && value.is_empty() {
            return Ok(());
        }
        self.field(name, |out| {
            marshal_string(value, out);
            Ok(())
        })
    }

    /// optional - a member that is omitted when `skip` is true (omitempty of an empty set).
    fn optional(&mut self, name: &str, skip: bool, f: impl FnOnce(&mut String) -> MR) -> MR {
        if skip {
            return Ok(());
        }
        self.field(name, f)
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
        let mut o = Obj::open(out);
        o.string_field("Sid", &self.sid.0, true)?;
        o.string_field("Effect", self.effect.0, false)?;
        o.optional("Action", self.actions.is_empty(), |out| self.actions.marshal_field(out))?;
        o.optional("NotAction", self.not_actions.is_empty(), |out| self.not_actions.marshal_field(out))?;
        o.optional("Resource", self.resources.is_empty(), |out| self.resources.marshal_field(out))?;
        o.optional("NotResource", self.not_resources.is_empty(), |out| self.not_resources.marshal_field(out))?;
        o.optional("Condition", self.conditions.is_empty(), |out| marshal_conditions(&self.conditions, out))?;
        o.close();
        Ok(())
    }
}

impl Policy {
    /// marshal - json.Marshal(Policy): ID (omitempty), Version, Statement ("null" when there are none).
    pub(super) fn marshal(&self, out: &mut String) -> MR {
        let mut o = Obj::open(out);
        o.string_field("ID", &self.id.0, true)?;
        o.string_field("Version", &self.version, false)?;
        o.field("Statement", |out| marshal_statements(&self.statements, out, super::statement::Statement::marshal))?;
        o.close();
        Ok(())
    }
}

impl BPStatement {
    pub(super) fn marshal(&self, out: &mut String) -> MR {
        let mut o = Obj::open(out);
        o.string_field("Sid", &self.sid.0, true)?;
        o.string_field("Effect", self.effect.0, false)?;
        o.field("Principal", |out| self.principal.marshal(out).map_err(|e| marshaler_err("*policy.Principal", &e)))?;
        o.field("Action", |out| self.actions.marshal_field(out))?;
        o.optional("NotAction", self.not_actions.is_empty(), |out| self.not_actions.marshal_field(out))?;
        o.field("Resource", |out| self.resources.marshal_field(out))?;
        o.optional("NotResource", self.not_resources.is_empty(), |out| self.not_resources.marshal_field(out))?;
        o.optional("Condition", self.conditions.is_empty(), |out| marshal_conditions(&self.conditions, out))?;
        o.close();
        Ok(())
    }
}

impl BucketPolicy {
    /// marshal - BucketPolicy.MarshalJSON: validates first, then encodes ID (omitempty), Version, Statement.
    pub(super) fn marshal(&self, out: &mut String) -> MR {
        self.is_valid().map_err(|e| marshaler_err("*policy.BucketPolicy", &e.to_string()))?;
        self.marshal_body(out).map_err(|e| marshaler_err("*policy.BucketPolicy", &e))
    }

    fn marshal_body(&self, out: &mut String) -> MR {
        let mut o = Obj::open(out);
        o.string_field("ID", &self.id.0, true)?;
        o.string_field("Version", &self.version, false)?;
        o.field("Statement", |out| marshal_statements(&self.statements, out, super::bucket_policy::BPStatement::marshal))?;
        o.close();
        Ok(())
    }
}

/// serialize_with - encodes a value with `f` and emits the text through a serde_json serializer.
fn serialize_with<S: Serializer>(s: S, f: impl FnOnce(&mut String) -> MR) -> std::result::Result<S::Ok, S::Error> {
    let mut text = String::new();
    f(&mut text).map_err(serde::ser::Error::custom)?;
    let raw = serde_json::value::RawValue::from_string(text).map_err(serde::ser::Error::custom)?;
    serde::Serialize::serialize(&raw, s)
}

macro_rules! serialize_by_marshal {
    ($($t:ty),*) => {
        $(impl serde::Serialize for $t {
            fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
                serialize_with(s, |t| self.marshal(t))
            }
        })*
    };
}

serialize_by_marshal!(Policy, BucketPolicy, Statement, BPStatement, ActionSet, ResourceSet, Resource, Principal);

impl serde::Serialize for Effect {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}
