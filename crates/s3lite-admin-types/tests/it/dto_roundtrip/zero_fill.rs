use serde::de::{DeserializeOwned, Deserializer, Visitor};
use serde::Serialize;
use serde_json::{Value, json};
use crate::dto_roundtrip::constants::CANDIDATES;
use crate::dto_roundtrip::probe::Probe;
use super::cases;

fn is_zero_leaf(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(test_bool) => !*test_bool,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Array(array) => array.is_empty(),
        Value::Object(object) => object.is_empty(),
    }
}

fn zero_leaves(value: &Value, ptr: &mut String, out: &mut Vec<String>) {
    match value {
        Value::Object(object) if !object.is_empty() => {
            for (k, child) in object {
                let keep = ptr.len();
                ptr.push('/');
                ptr.push_str(&k.replace('~', "~0").replace('/', "~1"));
                zero_leaves(child, ptr, out);
                ptr.truncate(keep);
            }
        }
        Value::Array(array) if !array.is_empty() => {
            for (i, child) in array.iter().enumerate() {
                let keep = ptr.len();
                ptr.push_str(&format!("/{i}"));
                zero_leaves(child, ptr, out);
                ptr.truncate(keep);
            }
        }
        other if is_zero_leaf(other) => out.push(ptr.clone()),
        _ => {}
    }
}

fn candidates_for(value: &Value) -> Vec<Value> {
    match value {
        Value::Bool(_) => vec![json!(true)],
        Value::Number(n) if n.is_f64() => vec![json!(1.5), json!(1)],
        Value::Number(_) => vec![json!(1)],
        Value::String(_) => vec![json!("x")],
        _ => CANDIDATES.iter().map(|candidate| serde_json::from_str(candidate).unwrap()).collect(),
    }
}

fn renormalise<T: Serialize + DeserializeOwned>(root: &Value) -> Option<Value> {
    let decoded: T = serde_json::from_value(root.clone()).ok()?;
    serde_json::to_value(&decoded).ok()
}

/// Puts the first candidate the type accepts at `ptr`; a candidate that the type ignores (unknown keys) is no fill.
fn try_fill<T: Serialize + DeserializeOwned>(root: &mut Value, ptr: &str) -> bool {
    let before = root.clone();
    let original = root.pointer(ptr).cloned().unwrap_or(Value::Null);
    for cand in candidates_for(&original) {
        *root.pointer_mut(ptr).unwrap() = cand;
        match renormalise::<T>(root) {
            Some(norm) if norm != before => {
                *root = norm;
                return true;
            }
            Some(_) => {}
            None => {}
        }
    }
    *root = before;
    false
}

fn field_names<T: DeserializeOwned>() -> Vec<&'static str> {
    let mut probe = Probe(Vec::new());
    let _ = T::deserialize(&mut probe);
    probe.0
}

/// Adds the keys a struct reads but its default value leaves out (`skip_serializing_if`), so they get filled too.
fn add_omitted_keys<T: Serialize + DeserializeOwned>(root: &mut Value) -> usize {
    let mut added = 0;
    for key in field_names::<T>() {
        let has = root.as_object().is_none_or(|object| object.contains_key(key));
        if has {
            continue;
        }
        let original = root.clone();
        root.as_object_mut().unwrap().insert(key.to_string(), Value::Null);
        let ptr = format!("/{}", key.replace('~', "~0").replace('/', "~1"));
        if try_fill::<T>(root, &ptr) && *root != original {
            added += 1;
        } else {
            *root = original;
        }
    }
    added
}

/// Fills every zero leaf the type accepts a non-zero value for; returns how many leaves were filled.
fn fill<T: Serialize + DeserializeOwned>(root: &mut Value) -> usize {
    let mut filled = add_omitted_keys::<T>(root);
    for _round in 0..5 {
        let mut leaves = Vec::new();
        zero_leaves(root, &mut String::new(), &mut leaves);
        let before = filled;
        for ptr in leaves {
            if root.pointer(&ptr).is_some() && try_fill::<T>(root, &ptr) {
                filled += 1;
            }
        }
        if filled == before {
            break;
        }
    }
    filled
}

fn to_v<T: Serialize>(subject: &T) -> Result<Value, String> {
    serde_json::to_value(subject).map_err(|error| format!("serialize: {error}"))
}

fn from_v<T: DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|error| format!("deserialize {value}: {error}"))
}

/// Round-trips the default and a filled instance of T; returns the number of filled leaves. `dup` copies a value,
/// `same` compares two values (types without `PartialEq` pass `None`).
pub fn check_with<T: Serialize + DeserializeOwned + Default + std::fmt::Debug>(dup: fn(&T) -> T, same: Option<fn(&T, &T) -> bool>) -> Result<usize, String> {
    let def = to_v(&T::default())?;
    if to_v(&from_v::<T>(&def)?)? != def {
        return Err("default value does not round trip".into());
    }
    check_empty_forms::<T>(&def)?;
    let mut filled = def;
    let n = fill::<T>(&mut filled);
    let decoded: T = from_v(&filled)?;
    let copy = dup(&decoded);
    if format!("{copy:?}").is_empty() {
        return Err("empty debug output".into());
    }
    check_same_values(same, &decoded, &copy, n, &filled)?;
    let out = to_v(&copy)?;
    if out != filled {
        return Err(format!("filled value changed on the wire: {filled} -> {out}"));
    }
    let text = serde_json::to_string(&decoded).map_err(|error| error.to_string())?;
    let again: T = serde_json::from_str(&text).map_err(|error| format!("from_str {text}: {error}"))?;
    if to_v(&again)? != filled {
        return Err("string round trip differs".into());
    }
    positional_form::<T>(&filled)?;
    Ok(n)
}

/// The empty object and the empty array are both the default value (when the type accepts them at all).
fn check_empty_forms<T: Serialize + DeserializeOwned>(def: &Value) -> Result<(), String> {
    // a document without any key is the default value (or the type has required fields)
    if let Ok(decoded) = serde_json::from_str::<T>("{}")
        && to_v(&decoded)? != *def {
            return Err("{} does not decode to the default value".into());
        }
    // the positional (array) form of a struct whose fields all have defaults is the default value too
    if let Ok(decoded) = serde_json::from_str::<T>("[]")
        && (to_v(&decoded)? != *def || to_v(&from_v::<T>(&json!([]))?)? != *def) {
            return Err("[] does not decode to the default value".into());
        }
    Ok(())
}

fn check_same_values<T: Default + std::fmt::Debug>(same: Option<fn(&T, &T) -> bool>, decoded: &T, copy: &T, n: usize, filled: &Value) -> Result<(), String> {
    if let Some(same) = same
        && (!same(decoded, copy) || (n > 0 && same(decoded, &T::default()))) {
            return Err(format!("PartialEq does not see the filled leaves (n={n}, filled={filled}, value={decoded:?})"));
        }
    Ok(())
}

/// A struct is also readable from an array of its fields (serde derives a sequence form for every struct). Go never
/// sends one, so only decoding must not fail in a way other than an error, and a decoded value must serialize.
fn positional_form<T: Serialize + DeserializeOwned>(filled: &Value) -> Result<(), String> {
    let Some(fields) = filled.as_object() else { return Ok(()) };
    let array = Value::Array(fields.values().cloned().collect());
    for decoded in [serde_json::from_value::<T>(array.clone()), serde_json::from_str::<T>(&array.to_string())].into_iter().flatten() {
        to_v(&decoded)?;
    }
    Ok(())
}

pub(super) fn check_eq<T: Serialize + DeserializeOwned + Default + Clone + PartialEq + std::fmt::Debug>() -> Result<usize, String> {
    check_with::<T>(T::clone, Some(|left, right| left == right))
}

pub(super) fn check_plain<T: Serialize + DeserializeOwned + Default + Clone + std::fmt::Debug>() -> Result<usize, String> {
    check_with::<T>(T::clone, None)
}

#[test]
fn every_dto_round_trips_default_and_filled() {
    let mut failures = Vec::new();
    let mut filled_total = 0;
    for (name, case) in cases() {
        match case() {
            Ok(n) => filled_total += n,
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    assert!(failures.is_empty(), "{} failing types:
{}", failures.len(), failures.join("
"));
    assert!(filled_total > 1000, "only {filled_total} leaves were exercised");
}
