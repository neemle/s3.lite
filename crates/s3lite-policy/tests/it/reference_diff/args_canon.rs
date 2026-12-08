use s3lite_policy::domain::policy as pol;
use serde_json::Value;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use crate::reference_diff::res::Res;

#[path = "../../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;

/// The recorded the reference documents name the ARNs of the original vendor; the engine under test reads the ones of the
/// active profile.
fn in_active_profile(text: String) -> String {
    text.replace(vendor_fixture::expect("arn_prefix"), s3lite_kernel::domain::kernel::vendor::active().arn_prefix())
}

pub(super) fn fixture(name: &str) -> String {
    in_active_profile(read_fixture(name))
}

fn read_fixture(name: &str) -> String {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reference_policy");
    let zst = directory.join(format!("{}.zst", name));
    if zst.exists() {
        let f = std::fs::File::open(zst).unwrap();
        return String::from_utf8(zstd::stream::decode_all(f).unwrap()).unwrap();
    }
    std::fs::read_to_string(directory.join(name)).unwrap()
}

pub(super) fn string_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

pub(super) fn strings(value: &Value) -> Vec<String> {
    value.as_array().map(|array| array.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default()
}

pub(super) fn cond_map(value: Option<&Value>) -> HashMap<String, Vec<String>> {
    let mut map = HashMap::new();
    if let Some(Value::Object(object)) = value {
        for (k, values) in object {
            map.insert(k.clone(), strings(values));
        }
    }
    map
}

fn args_of(value: &Value) -> pol::Args {
    let claims: HashMap<String, Value> = match value.get("claims") {
        Some(Value::Object(object)) => object.iter().map(|(k, value)| (k.clone(), value.clone())).collect(),
        _ => HashMap::new(),
    };
    pol::Args {
        account_name: string_field(value, "account").to_string(),
        groups: strings(value.get("groups").unwrap_or(&Value::Null)),
        action: pol::Action::from(string_field(value, "action")),
        original_action: pol::Action::from(string_field(value, "originalAction")),
        bucket_name: string_field(value, "bucket").to_string(),
        condition_values: cond_map(value.get("conditions")),
        is_owner: value.get("owner").and_then(serde_json::Value::as_bool).unwrap_or(false),
        object_name: string_field(value, "object").to_string(),
        claims: claims,
        deny_only: value.get("denyOnly").and_then(serde_json::Value::as_bool).unwrap_or(false),
    }
}

pub(super) fn bp_args_of(value: &Value) -> pol::BucketPolicyArgs {
    pol::BucketPolicyArgs {
        account_name: string_field(value, "account").to_string(),
        groups: strings(value.get("groups").unwrap_or(&Value::Null)),
        action: pol::Action::from(string_field(value, "action")),
        bucket_name: string_field(value, "bucket").to_string(),
        condition_values: cond_map(value.get("conditions")),
        is_owner: value.get("owner").and_then(serde_json::Value::as_bool).unwrap_or(false),
        object_name: string_field(value, "object").to_string(),
    }
}

/// outcome - "ok" or "err:<text>".
pub(super) fn outcome<T>(value: &anyhow::Result<T>) -> String {
    match value {
        Ok(_) => "ok".to_string(),
        Err(error) => format!("err:{}", error),
    }
}

/// norm_keys - the reference prints the unsupported condition keys of a statement in map iteration order, so the
/// order of the list inside "unsupported condition keys '[a b c]'" is not part of the comparison.
fn norm_keys(message: &str) -> String {
    const HEAD: &str = "unsupported condition keys '[";
    let Some(i) = message.find(HEAD) else { return message.to_string() };
    let rest = &message[i + HEAD.len()..];
    let Some(j) = rest.find("]'") else { return message.to_string() };
    let mut keys: Vec<&str> = rest[..j].split(' ').collect();
    keys.sort();
    format!("{}{}{}", &message[..i + HEAD.len()], keys.join(" "), &rest[j..])
}

/// expect_one_of - the Rust outcome has to be one of the (list of) the reference outcomes.
pub(super) fn expect_one_of(what: &str, got: &str, want: &Value) -> Res {
    let alts: Vec<&str> = match want {
        Value::Array(first) => first.iter().filter_map(|x| x.as_str()).collect(),
        Value::String(x) => vec![x.as_str()],
        _ => return Err(format!("{}: no expected value", what)),
    };
    let got_n = norm_keys(got);
    if alts.iter().any(|first| *first == got || norm_keys(first) == got_n) {
        return Ok(());
    }
    Err(format!("{}: rust {:?}, go {:?}", what, got, alts))
}

/// guard - runs f; Some(result) unless it panics (a panic is expected as "panic").
pub(super) fn guard<T>(f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f)).ok()
}

/// decision - the Rust decision (None = panic) has to be one of the reference outcomes (a bool, "panic", or a list of
/// them). Where the reference panics, Rust may panic or decide (see below).
fn decision(want: &Value, got: Option<bool>, what: &str, i: usize) -> Res {
    let alts: Vec<&Value> = match want {
        Value::Array(array) => array.iter().collect(),
        one => vec![one],
    };
    let ok = alts.iter().any(|w| match (w, got) {
        (Value::Bool(w), Some(value)) => *w == value,
        (Value::String(part), None) => part == "panic",
        // The reference indexes the first request value of a policy variable and panics on an empty list; the Rust
        // engine treats an empty list as "no replacement" instead (tests/it/panics.rs), so any decision is
        // acceptable here.
        (Value::String(part), Some(_)) => part == "panic",
        _ => false,
    });
    if ok {
        return Ok(());
    }
    Err(format!("{} #{}: rust {:?}, go {}", what, i, got, want))
}

pub(super) fn check_decisions(what: &str, want: &Value, got: Vec<Option<bool>>) -> Res {
    let w = want.as_array().ok_or_else(|| format!("{}: no expected decisions", what))?;
    if w.len() != got.len() {
        return Err(format!("{}: {} decisions, go {}", what, got.len(), w.len()));
    }
    for (i, (w, value)) in w.iter().zip(got).enumerate() {
        decision(w, value, what, i)?;
    }
    Ok(())
}

// ---- canonical JSON ----

fn reference_text(value: &Value) -> String {
    match value {
        Value::String(x) => {
            let mut out = String::new();
            pol::marshal_string(x, &mut out);
            out
        }
        other => other.to_string(),
    }
}

fn canon(value: Value, key: &str, in_cond: bool) -> Value {
    match value {
        Value::Object(message) => {
            let message = message.into_iter().map(|(k, entry)| {
                let test_canon = canon(entry, &k, in_cond || k == "Condition");
                (k, test_canon)
            });
            Value::Object(message.collect())
        }
        Value::Array(first) => {
            let mut first: Vec<Value> = first.into_iter().map(|entry| canon(entry, key, in_cond)).collect();
            if matches!(key, "Action" | "NotAction" | "Resource" | "NotResource" | "AWS") || in_cond {
                first.sort_by_key(reference_text);
            }
            Value::Array(first)
        }
        other => other,
    }
}

/// canon_policy - the canonical form with an empty Statement list taken as null.
fn canon_policy(value: Value) -> Value {
    let mut test_canon = canon(value, "", false);
    if let Value::Object(object) = &mut test_canon
        && let Some(Value::Array(array)) = object.get("Statement")
            && array.is_empty() {
                object.insert("Statement".to_string(), Value::Null);
            }
    test_canon
}

pub(super) fn check_marshal(want: &Value, got: anyhow::Result<Vec<u8>>) -> Res {
    let errs = strings(&want["marshalErr"]);
    let alts: Vec<Value> = want["json"].as_array().cloned().unwrap_or_default();
    let bytes = match got {
        Ok(second) => second,
        Err(error) if errs.contains(&error.to_string()) => return Ok(()),
        Err(error) => return Err(format!("marshal error: rust {:?}, go errors {:?} / encodings {}", error.to_string(), errs, alts.len())),
    };
    let text = String::from_utf8_lossy(&bytes).to_string();
    let parsed: Value = serde_json::from_str(&text).map_err(|error| format!("marshal: rust output is not JSON: {} ({})", error, text))?;
    let parsed = canon_policy(parsed);
    if !alts.iter().any(|item| canon_policy(item.clone()) == parsed) {
        return Err(format!("marshal: rust {}, go {:?}", text, alts));
    }
    if let Some(raw) = want.get("raw").and_then(|x| x.as_str())
        && !raw.contains("\"Statement\":[]") && raw != text {
            return Err(format!("marshal bytes: rust {}, go {}", text, raw));
        }
    Ok(())
}

// ---- ops ----

pub(super) fn op_policy(value: &Value, w: &Value) -> Res {
    let text = string_field(value, "policy");
    expect_one_of("ParseConfig", &outcome(&pol::parse_config(text.as_bytes())), &w["cfg"])?;
    expect_one_of("ParseConfigStrict", &outcome(&pol::parse_config_strict(text.as_bytes())), &w["strict"])?;
    let part = match pol::Policy::unmarshal_json(text.as_bytes()) {
        Ok(part) => {
            expect_one_of("Unmarshal", "ok", &w["unm"])?;
            part
        }
        Err(error) => return expect_one_of("Unmarshal", &format!("err:{}", error), &w["unm"]),
    };
    expect_one_of("Validate", &outcome(&part.ensure_valid()), &w["validate"])?;
    expect_one_of("ValidateStrict", &outcome(&part.validate_strict()), &w["validateStrict"])?;
    check_marshal(w, part.marshal_json())?;
    if w["empty"].as_bool() != Some(part.is_blank()) {
        return Err("IsEmpty differs".to_string());
    }
    let args: Vec<Option<bool>> = value["args"].as_array().unwrap().iter().map(|array| guard(|| part.is_allowed(&args_of(array)))).collect();
    check_decisions("IsAllowed", &w["allowed"], args)?;
    if let Some(other_value) = value["actions"].as_array().and_then(|array| array.first()).and_then(|x| x.as_str())
        && w["matchResource"].as_bool() != Some(part.match_resource(other_value)) {
            return Err("MatchResource differs".to_string());
        }
    Ok(())
}

pub(super) fn op_merge(value: &Value, w: &Value) -> Res {
    let mut ps = Vec::new();
    for array in value["policies"].as_array().unwrap() {
        match pol::Policy::unmarshal_json(array.as_str().unwrap().as_bytes()) {
            Ok(part) => ps.push(part),
            Err(error) => return expect_one_of("Unmarshal", &format!("err:{}", error), &w["unm"]),
        }
    }
    let merged = pol::merge_all_policies(&ps);
    check_marshal(w, merged.marshal_json())?;
    let args = value["args"].as_array().unwrap();
    let got: Vec<Option<bool>> = args.iter().map(|item| guard(|| merged.is_allowed(&args_of(item)))).collect();
    check_decisions("merged IsAllowed", &w["allowed"], got)
}
