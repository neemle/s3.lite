//! PORT OF go-src/internal/s3select/sql/jsonpath.go (129 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::s3select::sql::value;
use crate::internal::s3select::sql::parser::JSONPathElement;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::Value;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use base64::Engine as _;

use crate::internal::s3select::jstream;

// Sentinel errors: Go `var errX = errors.New(..)` -> fn returning a fresh anyhow error.
pub(crate) fn err_key_lookup() -> Error { anyhow!("Cannot look up key in non-object value") }
pub(crate) fn err_index_lookup() -> Error { anyhow!("Cannot look up array index in non-array value") }
pub(crate) fn err_wildcard_object_lookup() -> Error { anyhow!("Object wildcard used on non-object value") }
pub(crate) fn err_wildcard_array_lookup() -> Error { anyhow!("Array wildcard used on non-array value") }
pub(crate) fn err_wildcard_object_usage_invalid() -> Error { anyhow!("Invalid usage of object wildcard") }

/// Where a JSON path is: the record, a value of it, or what the path found.
pub(crate) enum PathNode<'a> {
    /// the record itself
    Record(&'a jstream::KVS),
    /// a value of the record (never a JSON null: that is `Null`)
    Value(&'a serde_json::Value),
    /// null
    Null,
    /// the key is not there
    Missing,
    /// the result of an array wildcard: what the rest of the path found in every element
    Each(Vec<PathNode<'a>>),
}

/// What a path found, as the FROM clause and the expressions use it.
pub(crate) enum Shape<'a> {
    /// an object: the fields are columns
    Object(jstream::KVS),
    /// an array (or the result of a wildcard): the elements are the rows
    Items(Vec<PathNode<'a>>),
    /// a key that is not there
    Missing,
    /// null, string, number or bool
    Scalar(serde_json::Value),
}

impl<'a> PathNode<'a> {
    pub(crate) fn of(value: &'a serde_json::Value) -> PathNode<'a> {
        match value {
            serde_json::Value::Null => PathNode::Null,
            other => PathNode::Value(other),
        }
    }

    pub(crate) fn shape(self) -> Shape<'a> {
        match self {
            PathNode::Record(kvs) => Shape::Object(kvs.clone()),
            PathNode::Value(serde_json::Value::Object(map)) => Shape::Object(jstream::kvs_from_map(map)),
            PathNode::Value(serde_json::Value::Array(items)) => Shape::Items(items.iter().map(PathNode::of).collect()),
            PathNode::Each(items) => Shape::Items(items),
            PathNode::Value(scalar) => Shape::Scalar(scalar.clone()),
            PathNode::Null => Shape::Scalar(serde_json::Value::Null),
            PathNode::Missing => Shape::Missing,
        }
    }

    /// The value of the key of an object.
    fn member(&self, key: &str) -> Option<Option<PathNode<'a>>> {
        match self {
            PathNode::Record(kvs) => Some(kvs.0.iter().find(|kv| kv.key == key).map(|kv| PathNode::of(&kv.value))),
            PathNode::Value(serde_json::Value::Object(map)) => Some(map.get(key).map(PathNode::of)),
            _ => None,
        }
    }

    fn is_object(&self) -> bool {
        matches!(self, PathNode::Record(_) | PathNode::Value(serde_json::Value::Object(_)))
    }

    /// The elements of an array.
    fn elements(self) -> Option<Vec<PathNode<'a>>> {
        match self.shape() {
            Shape::Items(items) => Some(items),
            _ => None,
        }
    }
}

// jsonpathEval evaluates a JSON path and returns the node at the path.
// What a wildcard found is flat: the array returned is the individual values.
pub(crate) fn jsonpath_eval<'a>(path: &[Arc<JSONPathElement>], node: PathNode<'a>) -> Result<PathNode<'a>> {
    if path.is_empty() || matches!(node, PathNode::Null) {
        return Ok(node);
    }
    let rest = &path[1..];

    match &*path[0] {
        JSONPathElement::Key(key) => jsonpath_key_eval(key.key_string(), rest, node),
        JSONPathElement::Index(index) => jsonpath_index_eval(*index as usize, rest, node),
        JSONPathElement::ObjectWildcard => jsonpath_object_wildcard_eval(rest, node),
        JSONPathElement::ArrayWildcard => jsonpath_array_wildcard_eval(rest, node),
    }
}

fn jsonpath_key_eval<'a>(key: &str, rest: &[Arc<JSONPathElement>], node: PathNode<'a>) -> Result<PathNode<'a>> {
    match node.member(key) {
        Some(Some(member)) => jsonpath_eval(rest, member),
        // Key not found - return nil result
        Some(None) => Ok(PathNode::Missing),
        None => Err(err_key_lookup()),
    }
}

fn jsonpath_index_eval<'a>(index: usize, rest: &[Arc<JSONPathElement>], node: PathNode<'a>) -> Result<PathNode<'a>> {
    let Some(elements) = node.elements() else { return Err(err_index_lookup()) };
    match elements.into_iter().nth(index) {
        Some(element) => jsonpath_eval(rest, element),
        None => Ok(PathNode::Null),
    }
}

fn jsonpath_object_wildcard_eval<'a>(rest: &[Arc<JSONPathElement>], node: PathNode<'a>) -> Result<PathNode<'a>> {
    if !node.is_object() {
        return Err(err_wildcard_object_lookup());
    }
    if !rest.is_empty() {
        return Err(err_wildcard_object_usage_invalid());
    }
    Ok(node)
}

fn jsonpath_array_wildcard_eval<'a>(rest: &[Arc<JSONPathElement>], node: PathNode<'a>) -> Result<PathNode<'a>> {
    let Some(elements) = node.elements() else { return Err(err_wildcard_array_lookup()) };

    // Lookup remainder of path in each array element and
    // make result array.
    let mut result: Vec<PathNode<'a>> = Vec::new();
    for element in elements {
        // Flatten what a wildcard found.
        match jsonpath_eval(rest, element)? {
            PathNode::Each(inner) => result.extend(inner),
            other => result.push(other),
        }
    }
    Ok(PathNode::Each(result))
}
