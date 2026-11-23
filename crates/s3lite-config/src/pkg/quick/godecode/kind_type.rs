use serde::de;
use serde::de::{DeserializeSeed, Deserializer, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::cell::RefCell;
use crate::pkg::quick::godecode::de_err::DeErr;
use crate::pkg::quick::godecode::names::Names;
use crate::pkg::quick::godecode::go_de::GoDe;
use crate::pkg::quick::godecode::probe::Probe;

pub(crate) fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// The Go type of a slice or a map whose element type the probe learned (`interface {}` when it learned none).
pub(super) fn container_type(prefix: &str, element: &str) -> String {
    format!("{prefix}{}", if element.is_empty() { "interface {}" } else { element })
}

// the Go name of the type a visitor wants, learned by running it against the recording deserializer
pub(super) fn wanted<F: FnOnce(Probe<'_>)>(names: &Names, ask: F) -> String {
    let out = RefCell::new(String::new());
    ask(Probe { out: &out, names });
    // every Probe entry point that the callers use records a name before it fails
    out.into_inner()
}

pub(super) fn type_err(value: &str, ty: &str) -> DeErr {
    DeErr(format!("unable to parse JSON, type '{}' cannot be converted into the Go '{}' type", value, ty))
}

/// Decode `value` into T the way encoding/json decodes into a Go value.
pub fn decode<T: de::DeserializeOwned>(value: Value, names: &Names) -> Result<T, DeErr> {
    T::deserialize(GoDe { value, names })
}

// the key as the struct names its field: an exact match, else the first field that equals it ignoring case
pub(super) fn match_field(fields: &[&str], key: String) -> String {
    if fields.contains(&key.as_str()) {
        return key;
    }
    let folded = key.to_lowercase();
    fields
        .iter()
        .find(|f| f.to_lowercase() == folded)
        .map_or(key, std::string::ToString::to_string)
}

// two keys that name the same field (`in` and `IN`) both decode into it: objects merge, any other later value replaces
pub(super) fn merge_duplicates(entries: Vec<(String, Value)>) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = Vec::with_capacity(entries.len());
    for (k, value) in entries {
        match out.iter_mut().find(|(ok, _)| *ok == k) {
            Some((_, old)) => match (old, value) {
                (Value::Object(existing), Value::Object(incoming)) => existing.extend(incoming),
                (old, value) => *old = value,
            },
            None => out.push((k, value)),
        }
    }
    out
}
