//! PORT OF go-src/internal/s3select/sql/jsonpath.go (129 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::s3select::jstream;
use crate::vendor::simdjson;

// Sentinel errors: Go `var errX = errors.New(..)` -> fn returning a fresh anyhow error.
pub(crate) fn err_key_lookup() -> Error { anyhow!("Cannot look up key in non-object value") }
pub(crate) fn err_index_lookup() -> Error { anyhow!("Cannot look up array index in non-array value") }
pub(crate) fn err_wildcard_object_lookup() -> Error { anyhow!("Object wildcard used on non-object value") }
pub(crate) fn err_wildcard_array_lookup() -> Error { anyhow!("Array wildcard used on non-array value") }
pub(crate) fn err_wildcard_object_usage_invalid() -> Error { anyhow!("Invalid usage of object wildcard") }

type AnyVal = Arc<dyn std::any::Any + Send + Sync>;

// jsonpathEval evaluates a JSON path and returns the value at the path.
// If the value should be considered flat (from wildcards) any array returned should be considered individual values.
pub(crate) fn jsonpath_eval(path: &[Arc<JSONPathElement>], value: &Any) -> Result<(Any, bool)> {
    // fmt.Printf("JPATHexpr: %v jsonobj: %v\n\n", p, v)
    if path.is_empty() || value.is_none() {
        return Ok((value.clone(), false));
    }
    let va = value.as_ref().unwrap();
    let rest = &path[1..];

    if let Some(key) = path[0].key.as_ref() {
        jsonpath_key_eval(&key.key_string(), rest, va)
    } else if let Some(idx) = path[0].index {
        jsonpath_index_eval(idx as usize, rest, va)
    } else if path[0].object_wildcard {
        jsonpath_object_wildcard_eval(rest, value, va)
    } else if path[0].array_wildcard {
        jsonpath_array_wildcard_eval(rest, va)
    } else {
        panic!("cannot reach here")
    }
}

fn jsonpath_key_eval(key: &str, rest: &[Arc<JSONPathElement>], va: &AnyVal) -> Result<(Any, bool)> {
    if let Some(kvs) = va.downcast_ref::<jstream::KVS>() {
        return match kvs.0.iter().find(|kv| kv.key == key) {
            Some(kv) => jsonpath_eval(rest, &json_to_any(&kv.value)),
            // Key not found - return nil result
            None => Ok((Some(Arc::new(Missing {})), false)),
        };
    }
    let Some(kvs) = va.downcast_ref::<simdjson::Object>() else { return Err(err_key_lookup()) };
    let Some(element) = kvs.find_key(key, None) else {
        // Key not found - return nil result
        return Ok((Some(Arc::new(Missing {})), false));
    };
    let val = iter_to_value(element.iter)?;
    jsonpath_eval(rest, &val)
}

fn jsonpath_index_eval(index: usize, rest: &[Arc<JSONPathElement>], va: &AnyVal) -> Result<(Any, bool)> {
    let Some(arr) = va.downcast_ref::<Vec<Any>>() else { return Err(err_index_lookup()) };
    match arr.get(index) {
        Some(element) => jsonpath_eval(rest, element),
        None => Ok((None, false)),
    }
}

fn jsonpath_object_wildcard_eval(rest: &[Arc<JSONPathElement>], value: &Any, va: &AnyVal) -> Result<(Any, bool)> {
    if va.downcast_ref::<jstream::KVS>().is_none() && va.downcast_ref::<simdjson::Object>().is_none() {
        return Err(err_wildcard_object_lookup());
    }
    if !rest.is_empty() {
        return Err(err_wildcard_object_usage_invalid());
    }
    Ok((value.clone(), false))
}

fn jsonpath_array_wildcard_eval(rest: &[Arc<JSONPathElement>], va: &AnyVal) -> Result<(Any, bool)> {
    let Some(arr) = va.downcast_ref::<Vec<Any>>() else { return Err(err_wildcard_array_lookup()) };

    // Lookup remainder of path in each array element and
    // make result array.
    let mut result: Vec<Any> = Vec::new();
    for element in arr.iter() {
        let (rval, flatten) = jsonpath_eval(rest, element)?;
        // Flatten if array.
        if flatten && let Some(inner) = rval.as_ref().and_then(|value| value.downcast_ref::<Vec<Any>>()) {
            result.extend(inner.iter().cloned());
            continue;
        }
        result.push(rval);
    }
    Ok((Some(Arc::new(result)), true))
}
