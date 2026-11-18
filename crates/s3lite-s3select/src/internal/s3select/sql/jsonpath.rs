//! PORT OF go-src/internal/s3select/sql/jsonpath.go (129 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::s3select::jstream;
use crate::vendor::simdjson;

// Sentinel errors: Go `var errX = errors.New(..)` -> fn returning a fresh anyhow error.
pub(crate) fn errKeyLookup() -> Error { anyhow!("Cannot look up key in non-object value") }
pub(crate) fn errIndexLookup() -> Error { anyhow!("Cannot look up array index in non-array value") }
pub(crate) fn errWildcardObjectLookup() -> Error { anyhow!("Object wildcard used on non-object value") }
pub(crate) fn errWildcardArrayLookup() -> Error { anyhow!("Array wildcard used on non-array value") }
pub(crate) fn errWildcardObjectUsageInvalid() -> Error { anyhow!("Invalid usage of object wildcard") }

type anyVal = Arc<dyn std::any::Any + Send + Sync>;

// jsonpathEval evaluates a JSON path and returns the value at the path.
// If the value should be considered flat (from wildcards) any array returned should be considered individual values.
pub(crate) fn jsonpathEval(p: &[Arc<JSONPathElement>], v: &any) -> Result<(any, bool)> {
    // fmt.Printf("JPATHexpr: %v jsonobj: %v\n\n", p, v)
    if p.is_empty() || v.is_none() {
        return Ok((v.clone(), false));
    }
    let va = v.as_ref().unwrap();
    let rest = &p[1..];

    if let Some(key) = p[0].Key.as_ref() {
        jsonpathKeyEval(&key.keyString(), rest, va)
    } else if let Some(idx) = p[0].Index {
        jsonpathIndexEval(idx as usize, rest, va)
    } else if p[0].ObjectWildcard {
        jsonpathObjectWildcardEval(rest, v, va)
    } else if p[0].ArrayWildcard {
        jsonpathArrayWildcardEval(rest, va)
    } else {
        panic!("cannot reach here")
    }
}

fn jsonpathKeyEval(key: &str, rest: &[Arc<JSONPathElement>], va: &anyVal) -> Result<(any, bool)> {
    if let Some(kvs) = va.downcast_ref::<jstream::KVS>() {
        return match kvs.0.iter().find(|kv| kv.Key == key) {
            Some(kv) => jsonpathEval(rest, &JSONToAny(&kv.Value)),
            // Key not found - return nil result
            None => Ok((Some(Arc::new(Missing {})), false)),
        };
    }
    let Some(kvs) = va.downcast_ref::<simdjson::Object>() else { return Err(errKeyLookup()) };
    let Some(elem) = kvs.FindKey(key, None) else {
        // Key not found - return nil result
        return Ok((Some(Arc::new(Missing {})), false));
    };
    let val = IterToValue(elem.Iter)?;
    jsonpathEval(rest, &val)
}

fn jsonpathIndexEval(idx: usize, rest: &[Arc<JSONPathElement>], va: &anyVal) -> Result<(any, bool)> {
    let Some(arr) = va.downcast_ref::<Vec<any>>() else { return Err(errIndexLookup()) };
    match arr.get(idx) {
        Some(elem) => jsonpathEval(rest, elem),
        None => Ok((None, false)),
    }
}

fn jsonpathObjectWildcardEval(rest: &[Arc<JSONPathElement>], v: &any, va: &anyVal) -> Result<(any, bool)> {
    if va.downcast_ref::<jstream::KVS>().is_none() && va.downcast_ref::<simdjson::Object>().is_none() {
        return Err(errWildcardObjectLookup());
    }
    if !rest.is_empty() {
        return Err(errWildcardObjectUsageInvalid());
    }
    Ok((v.clone(), false))
}

fn jsonpathArrayWildcardEval(rest: &[Arc<JSONPathElement>], va: &anyVal) -> Result<(any, bool)> {
    let Some(arr) = va.downcast_ref::<Vec<any>>() else { return Err(errWildcardArrayLookup()) };

    // Lookup remainder of path in each array element and
    // make result array.
    let mut result: Vec<any> = Vec::new();
    for a in arr.iter() {
        let (rval, flatten) = jsonpathEval(rest, a)?;
        // Flatten if array.
        if flatten && let Some(inner) = rval.as_ref().and_then(|r| r.downcast_ref::<Vec<any>>()) {
            result.extend(inner.iter().cloned());
            continue;
        }
        result.push(rval);
    }
    Ok((Some(Arc::new(result)), true))
}
