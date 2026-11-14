//! PORT OF go-src/internal/s3select/sql/jsonpath.go (129 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::s3select::jstream;
use crate::vendor::simdjson;

// Sentinel errors: Go `var errX = errors.New(..)` -> fn returning a fresh anyhow error.
pub fn errKeyLookup() -> Error { anyhow!("Cannot look up key in non-object value") }
pub fn errIndexLookup() -> Error { anyhow!("Cannot look up array index in non-array value") }
pub fn errWildcardObjectLookup() -> Error { anyhow!("Object wildcard used on non-object value") }
pub fn errWildcardArrayLookup() -> Error { anyhow!("Array wildcard used on non-array value") }
pub fn errWildcardObjectUsageInvalid() -> Error { anyhow!("Invalid usage of object wildcard") }

// jsonpathEval evaluates a JSON path and returns the value at the path.
// If the value should be considered flat (from wildcards) any array returned should be considered individual values.
pub fn jsonpathEval(p: &[Arc<JSONPathElement>], v: &any) -> Result<(any, bool)> {
    // fmt.Printf("JPATHexpr: %v jsonobj: %v\n\n", p, v)
    if p.len() == 0 || v.is_none() {
        return Ok((v.clone(), false));
    }
    let va = v.as_ref().unwrap();

    if p[0].Key.is_some() {
        let key = p[0].Key.as_ref().unwrap().keyString();

        if let Some(kvs) = va.downcast_ref::<jstream::KVS>() {
            for kv in kvs.0.iter() {
                if kv.Key == key {
                    return jsonpathEval(&p[1..], &JSONToAny(&kv.Value));
                }
            }
            // Key not found - return nil result
            return Ok((Some(Arc::new(Missing {})), false));
        } else if let Some(kvs) = va.downcast_ref::<simdjson::Object>() {
            let elem = kvs.FindKey(&key, None);
            let elem = match elem {
                None => {
                    // Key not found - return nil result
                    return Ok((Some(Arc::new(Missing {})), false));
                }
                Some(e) => e,
            };
            let val = IterToValue(elem.Iter)?;
            return jsonpathEval(&p[1..], &val);
        } else {
            return Err(errKeyLookup());
        }
    } else if p[0].Index.is_some() {
        let idx = p[0].Index.unwrap();

        let arr = match va.downcast_ref::<Vec<any>>() {
            Some(a) => a,
            None => return Err(errIndexLookup()),
        };

        if idx as usize >= arr.len() {
            return Ok((None, false));
        }
        return jsonpathEval(&p[1..], &arr[idx as usize]);
    } else if p[0].ObjectWildcard {
        if va.downcast_ref::<jstream::KVS>().is_some() {
            if p[1..].len() > 0 {
                return Err(errWildcardObjectUsageInvalid());
            }

            return Ok((v.clone(), false));
        } else if va.downcast_ref::<simdjson::Object>().is_some() {
            if p[1..].len() > 0 {
                return Err(errWildcardObjectUsageInvalid());
            }

            return Ok((v.clone(), false));
        } else {
            return Err(errWildcardObjectLookup());
        }
    } else if p[0].ArrayWildcard {
        let arr = match va.downcast_ref::<Vec<any>>() {
            Some(a) => a,
            None => return Err(errWildcardArrayLookup()),
        };

        // Lookup remainder of path in each array element and
        // make result array.
        let mut result: Vec<any> = Vec::new();
        for a in arr.iter() {
            let (rval, flatten) = jsonpathEval(&p[1..], a)?;

            if flatten {
                // Flatten if array.
                if let Some(arr) = rval.as_ref().and_then(|r| r.downcast_ref::<Vec<any>>()) {
                    result.extend(arr.iter().cloned());
                    continue;
                }
            }
            result.push(rval);
        }
        return Ok((Some(Arc::new(result)), true));
    }
    panic!("cannot reach here")
}
