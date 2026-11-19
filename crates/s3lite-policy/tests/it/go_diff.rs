//! Differential test of the IAM / bucket policy engine against the real Go code (DOS-83).
//!
//! tests/fixtures/go_policy/cases.jsonl(.zst) is a stream of test cases (policies, requests, patterns, ...), and
//! expected.jsonl(.zst) the result the Go engine (pkg/policy, built by
//! scripts/go_policy/regen.sh) produced for the same line. This test feeds every case to the Rust engine and requires
//! identical results: validation / parse error texts, evaluation decisions, JSON encoding, constant tables.
//!
//! Go map iteration is random, so the Go side records every distinct outcome ("alts") of an operation whose result
//! can depend on it; the Rust result must be one of them.
//! POLICY_DIFF_REPORT=<file> writes every mismatch to a file, POLICY_DIFF_SHOW=<n> prints n of them (default 25).
use serde_json::Value;
use s3lite_policy::domain::policy as pol;
use s3lite_policy::domain::policy::condition;
use std::collections::{BTreeMap, HashMap};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

fn fixture(name: &str) -> String {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/go_policy");
    let zst = directory.join(format!("{}.zst", name));
    if zst.exists() {
        let f = std::fs::File::open(zst).unwrap();
        return String::from_utf8(zstd::stream::decode_all(f).unwrap()).unwrap();
    }
    std::fs::read_to_string(directory.join(name)).unwrap()
}

type Res = Result<(), String>;

fn string_field<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().map(|array| array.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default()
}

fn cond_map(value: Option<&Value>) -> HashMap<String, Vec<String>> {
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

fn bp_args_of(value: &Value) -> pol::BucketPolicyArgs {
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
fn outcome<T>(value: &anyhow::Result<T>) -> String {
    match value {
        Ok(_) => "ok".to_string(),
        Err(error) => format!("err:{}", error),
    }
}

/// norm_keys - Go prints the unsupported condition keys of a statement in map iteration order, so the order of the
/// list inside "unsupported condition keys '[a b c]'" is not part of the comparison.
fn norm_keys(message: &str) -> String {
    const HEAD: &str = "unsupported condition keys '[";
    let Some(i) = message.find(HEAD) else { return message.to_string() };
    let rest = &message[i + HEAD.len()..];
    let Some(j) = rest.find("]'") else { return message.to_string() };
    let mut keys: Vec<&str> = rest[..j].split(' ').collect();
    keys.sort();
    format!("{}{}{}", &message[..i + HEAD.len()], keys.join(" "), &rest[j..])
}

/// expect_one_of - the Rust outcome has to be one of the (list of) Go outcomes.
fn expect_one_of(what: &str, got: &str, want: &Value) -> Res {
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

/// guard - runs f; Some(result) unless it panics (a Go panic is expected as "panic").
fn guard<T>(f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f)).ok()
}

/// decision - the Rust decision (None = panic) has to be one of the Go outcomes (a bool, "panic", or a list of them).
/// Where Go panics, Rust may panic or decide (see below).
fn decision(want: &Value, got: Option<bool>, what: &str, i: usize) -> Res {
    let alts: Vec<&Value> = match want {
        Value::Array(array) => array.iter().collect(),
        one => vec![one],
    };
    let ok = alts.iter().any(|w| match (w, got) {
        (Value::Bool(w), Some(value)) => *w == value,
        (Value::String(part), None) => part == "panic",
        // Go indexes the first request value of a policy variable and panics on an empty list; the Rust engine
        // treats an empty list as "no replacement" instead (tests/it/panics.rs), so any decision is acceptable here.
        (Value::String(part), Some(_)) => part == "panic",
        _ => false,
    });
    if ok {
        return Ok(());
    }
    Err(format!("{} #{}: rust {:?}, go {}", what, i, got, want))
}

fn check_decisions(what: &str, want: &Value, got: Vec<Option<bool>>) -> Res {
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

fn go_text(value: &Value) -> String {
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
                first.sort_by_key(go_text);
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

fn check_marshal(want: &Value, got: anyhow::Result<Vec<u8>>) -> Res {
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

fn op_policy(value: &Value, w: &Value) -> Res {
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

fn op_merge(value: &Value, w: &Value) -> Res {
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

fn op_bucketpolicy(value: &Value, w: &Value) -> Res {
    let text = string_field(value, "policy");
    let bucket = string_field(value, "bucket");
    expect_one_of("ParseBucketPolicyConfig", &outcome(&pol::parse_bucket_policy_config(text.as_bytes(), bucket)), &w["cfg"])?;
    let part = match pol::BucketPolicy::unmarshal_json(text.as_bytes()) {
        Ok(part) => {
            expect_one_of("Unmarshal", "ok", &w["unm"])?;
            part
        }
        Err(error) => return expect_one_of("Unmarshal", &format!("err:{}", error), &w["unm"]),
    };
    expect_one_of("Validate", &outcome(&part.ensure_valid(bucket)), &w["validate"])?;
    check_marshal(w, part.marshal_json())?;
    let args: Vec<Option<bool>> = value["args"].as_array().unwrap().iter().map(|array| guard(|| part.is_allowed(&bp_args_of(array)))).collect();
    check_decisions("BucketPolicy.IsAllowed", &w["allowed"], args)
}

fn op_wildcard(value: &Value, w: &Value) -> Res {
    let pairs = value["pairs"].as_array().unwrap();
    let res = w["res"].as_array().unwrap();
    for (i, (part, other_value)) in pairs.iter().zip(res).enumerate() {
        let (pat, txt) = (part[0].as_str().unwrap(), part[1].as_str().unwrap());
        let got = [
            s3lite_kernel::domain::kernel::wildcard::match_(pat, txt),
            s3lite_kernel::domain::kernel::wildcard::match_simple(pat, txt),
            s3lite_kernel::domain::kernel::wildcard::match_as_pattern_prefix(pat, txt),
            s3lite_kernel::domain::kernel::wildcard::has(pat),
        ];
        let want: Vec<bool> = other_value.as_array().unwrap().iter().map(|x| x.as_bool().unwrap()).collect();
        if want != got {
            return Err(format!("wildcard #{} pattern {:?} text {:?}: rust {:?}, go {:?}", i, pat, txt, got, want));
        }
    }
    Ok(())
}

fn op_claims(value: &Value, w: &Value) -> Res {
    let claims: HashMap<String, Value> = match &value["claims"] {
        Value::Object(object) => object.iter().map(|(k, other_value)| (k.clone(), other_value.clone())).collect(),
        _ => HashMap::new(),
    };
    let (set, ok) = pol::get_values_from_claims(&claims, string_field(value, "name"));
    let got: Vec<String> = set.to_slice();
    if got != strings(&w["set"]) || Some(ok) != w["ok"].as_bool() {
        return Err(format!("claims {}: rust {:?}/{}, go {}/{}", value["claims"], got, ok, w["set"], w["ok"]));
    }
    Ok(())
}

fn op_resource(value: &Value, w: &Value) -> Res {
    let other_value = match pol::parse_resource(string_field(value, "policy")) {
        Ok(other_value) => other_value,
        Err(error) => return expect_one_of("ParseResource", &format!("err:{}", error), &w["parse"]),
    };
    expect_one_of("ParseResource", "ok", &w["parse"])?;
    let bucket = string_field(value, "bucket");
    let facts = [
        ("type", Value::from(other_value.type_.0)),
        ("pattern", Value::from(other_value.pattern.clone())),
        ("valid", Value::from(other_value.is_valid())),
        ("bare", Value::from(other_value.is_bare_arn())),
        ("string", Value::from(other_value.string())),
    ];
    for (k, third_value) in facts {
        if w[k] != third_value {
            return Err(format!("resource {:?} {}: rust {}, go {}", string_field(value, "policy"), k, third_value, w[k]));
        }
    }
    expect_one_of("Resource.ValidateBucket", &outcome(&other_value.validate_bucket(bucket)), &w["validateBucket"])?;
    let cv = cond_map(value.get("cond"));
    let got: Vec<Option<bool>> = value["actions"].as_array().unwrap().iter().map(|array| guard(|| other_value.match_(array.as_str().unwrap(), &cv))).collect();
    check_decisions(&format!("Resource {:?} Match", string_field(value, "policy")), &w["match"], got)
}

fn op_probe(value: &Value, w: &Value) -> Res {
    let rows = w["rows"].as_array().unwrap();
    for (name, row) in value["actions"].as_array().unwrap().iter().zip(rows) {
        let name = name.as_str().unwrap();
        let action = pol::Action::from(name);
        let keys: Vec<String> = pol::IAM_ACTION_CONDITION_KEY_MAP.lookup(action).iter().map(s3lite_policy::domain::policy::condition::Key::string).collect();
        let got = [
            ("valid", action.is_valid()),
            ("object", action.is_object_action()),
            ("admin", pol::AdminAction::from(name).is_valid()),
            ("adminRes", pol::AdminAction::from(name).has_resource()),
            ("kms", pol::kms_action_is_valid(name)),
            ("sts", pol::STSAction(action).is_valid()),
            ("table", pol::TableAction(action).is_valid()),
            ("vectors", pol::VectorsAction(action).is_valid()),
        ];
        for (k, other_value) in got {
            if row[k].as_bool() != Some(other_value) {
                return Err(format!("probe {:?} {}: rust {}, go {}", name, k, other_value, row[k]));
            }
        }
        let mut want = strings(&row["keys"]);
        want.sort();
        let mut keys = keys;
        keys.sort();
        if keys != want {
            return Err(format!("probe {:?} keys: rust {:?}, go {:?}", name, keys, want));
        }
    }
    Ok(())
}

fn names<T: ToString>(value: impl IntoIterator<Item = T>) -> Vec<String> {
    let mut value: Vec<String> = value.into_iter().map(|x| x.to_string()).collect();
    value.sort();
    value
}

fn same(what: &str, got: Vec<String>, want: &Value) -> Res {
    if got == strings(want) {
        return Ok(());
    }
    let want = strings(want);
    let missing: Vec<&String> = want.iter().filter(|x| !got.contains(x)).collect();
    let extra: Vec<&String> = got.iter().filter(|x| !want.contains(x)).collect();
    Err(format!("{}: missing in rust {:?}, extra in rust {:?}", what, missing, extra))
}

fn key_map(what: &str, got: BTreeMap<String, Vec<String>>, want: &Value) -> Res {
    let want = want.as_object().unwrap();
    same(&format!("{} actions", what), got.keys().cloned().collect(), &Value::from(want.keys().cloned().collect::<Vec<_>>()))?;
    for (first, keys) in want {
        let mut test_got = got[first].clone();
        test_got.sort();
        same(&format!("{} keys of {}", what, first), test_got, keys)?;
    }
    Ok(())
}

fn keyset_strings(k: condition::KeySet) -> Vec<String> {
    k.iter().map(s3lite_policy::domain::policy::condition::Key::string).collect()
}

fn op_static(w: &Value) -> Res {
    same("SupportedActions", names(pol::SUPPORTED_ACTIONS.iter()), &w["supportedActions"])?;
    same("SupportedObjectActions", names(pol::SUPPORTED_OBJECT_ACTIONS.iter()), &w["supportedObjectActions"])?;
    same("SupportedAdminActions", names(pol::SUPPORTED_ADMIN_ACTIONS.iter()), &w["supportedAdminActions"])?;
    same("AdminActionsWithResource", names(pol::ADMIN_ACTIONS_WITH_RESOURCE.iter()), &w["adminActionsWithResource"])?;
    same("SupportedTableActions", names(pol::SUPPORTED_TABLE_ACTIONS.iter()), &w["supportedTableActions"])?;
    same("SupportedVectorsActions", names(pol::SUPPORTED_VECTORS_ACTIONS.iter()), &w["supportedVectorsActions"])?;
    same("supportedKMSActions", names(pol::SUPPORTED_KMS_ACTIONS.iter()), &w["kmsActions"])?;
    same("supportedSTSActions", names(pol::SUPPORTED_STS_ACTIONS.iter()), &w["stsActions"])?;
    let ordered = |key_names: &Vec<condition::KeyName>| key_names.iter().map(s3lite_policy::domain::policy::condition::KeyName::string).collect::<Vec<_>>();
    for (what, got, want) in [
        ("AllSupportedKeys", ordered(&condition::ALL_SUPPORTED_KEYS), "allSupportedKeys"),
        ("CommonKeys", ordered(&condition::COMMON_KEYS), "commonKeys"),
        ("JWTKeys", ordered(&condition::JWT_KEYS), "jwtKeys"),
        ("AllSupportedAdminKeys", ordered(&condition::ALL_SUPPORTED_ADMIN_KEYS), "adminKeys"),
        ("AllSupportedSTSKeys", ordered(&condition::ALL_SUPPORTED_STS_KEYS), "stsKeys"),
    ] {
        if got != strings(&w[want]) {
            return Err(format!("{}: rust {:?}, go {:?}", what, got, strings(&w[want])));
        }
    }
    same("condition names", names(condition::NAMES.iter()), &w["names"])?;
    same("condition qualifiers", names(condition::QUALIFIERS.iter()), &w["qualifiers"])?;
    let iam: BTreeMap<String, Vec<String>> = pol::IAM_ACTION_CONDITION_KEY_MAP.0.iter().map(|(left, k)| (left.0.to_string(), names(keyset_strings(k.clone())))).collect();
    key_map("IAMActionConditionKeyMap", iam, &w["iamKeyMap"])?;
    let vec: BTreeMap<String, Vec<String>> = pol::VECTORS_ACTION_CONDITION_KEY_MAP.iter().map(|(left, k)| (left.0.to_string(), names(keyset_strings(k.clone())))).collect();
    key_map("VectorsActionConditionKeyMap", vec, &w["vectorsKeyMap"])?;
    let table: BTreeMap<String, Vec<String>> = pol::SUPPORTED_TABLE_ACTIONS.iter().map(|name| (name.to_string(), names(keyset_strings(pol::table_action_keys(pol::Action(name)))))).collect();
    key_map("tableActionConditionKeyMap", table, &w["tableKeyMap"])?;
    let admin: BTreeMap<String, Vec<String>> = pol::SUPPORTED_ADMIN_ACTIONS.iter().map(|name| (name.to_string(), names(keyset_strings(pol::admin_action_keys(name))))).collect();
    key_map("adminActionConditionKeyMap", admin, &w["adminKeyMap"])?;
    let sts: BTreeMap<String, Vec<String>> = pol::SUPPORTED_STS_ACTIONS.iter().map(|name| (name.to_string(), names(keyset_strings(pol::sts_action_keys(name))))).collect();
    key_map("stsActionConditionKeyMap", sts, &w["stsKeyMap"])?;
    op_static_consts(w)?;
    op_static_implicit(w)?;
    op_static_canned(w)
}

fn op_static_consts(w: &Value) -> Res {
    let facts = [
        ("defaultVersion", pol::DEFAULT_VERSION.to_string()),
        ("policyName", pol::POLICY_NAME.to_string()),
        ("sessionPolicyName", pol::SESSION_POLICY_NAME.to_string()),
    ];
    for (k, value) in facts {
        if string_field(w, k) != value {
            return Err(format!("{}: rust {:?}, go {:?}", k, value, string_field(w, k)));
        }
    }
    let prefixes = vec![pol::RESOURCE_ARN_PREFIX.to_string(), pol::RESOURCE_ARNS3_TABLES_PREFIX.to_string(), pol::RESOURCE_ARNKMS_PREFIX.to_string()];
    if prefixes != strings(&w["arnPrefixes"]) {
        return Err("ARN prefixes differ".to_string());
    }
    Ok(())
}

/// op_static_implicit - what an action of a statement implicitly allows (ActionSet.Match), checked on the universe.
fn op_static_implicit(w: &Value) -> Res {
    let universe: Vec<pol::Action> = pol::SUPPORTED_ACTIONS.iter().chain(pol::SUPPORTED_TABLE_ACTIONS).map(|name| pol::Action(name)).collect();
    for (k, implied) in w["implicitActions"].as_object().unwrap() {
        let set = pol::new_action_set(pol::Action::from(k.as_str()));
        let implied = strings(implied);
        for test_universe in universe.iter() {
            let want = test_universe.0 == k || pol::Action::from(k.as_str()).match_(*test_universe) || implied.iter().any(|i| i == test_universe.0);
            if set.match_(*test_universe) != want {
                return Err(format!("implicit actions of {}: {} rust {}, go {}", k, test_universe.0, !want, want));
            }
        }
    }
    Ok(())
}

fn op_static_canned(w: &Value) -> Res {
    let canned = w["canned"].as_array().unwrap();
    let rust = &*pol::DEFAULT_POLICIES;
    let want_names: Vec<String> = canned.iter().map(|item| string_field(item, "name").to_string()).collect();
    let got_names: Vec<String> = rust.iter().map(|other_item| other_item.name.clone()).collect();
    if want_names != got_names {
        return Err(format!("DefaultPolicies names: rust {:?}, go {:?}", got_names, want_names));
    }
    for (item, other_item) in canned.iter().zip(rust.iter()) {
        let wrap = serde_json::json!({ "json": item["json"], "marshalErr": item["err"] });
        check_marshal(&wrap, other_item.definition.marshal_json()).map_err(|error| format!("canned policy {}: {}", other_item.name, error))?;
    }
    Ok(())
}

fn op_sprint(value: &Value, w: &Value) -> Res {
    let want = strings(&w["res"]);
    for (i, token) in value["actions"].as_array().unwrap().iter().enumerate() {
        let got = pol::unmarshal_node(token.as_str().unwrap().as_bytes()).map(|n| pol::sprint_node(&n)).unwrap_or_else(|error| format!("err:{}", error));
        if got != want[i] {
            return Err(format!("sprint {:?}: rust {:?}, go {:?}", token, got, want[i]));
        }
    }
    Ok(())
}

fn run_case(value: &Value, w: &Value) -> Res {
    match string_field(value, "op") {
        "policy" => op_policy(value, w),
        "merge" => op_merge(value, w),
        "bucketpolicy" => op_bucketpolicy(value, w),
        "wildcard" => op_wildcard(value, w),
        "claims" => op_claims(value, w),
        "resource" => op_resource(value, w),
        "probe" => op_probe(value, w),
        "static" => op_static(w),
        "sprint" => op_sprint(value, w),
        other => Err(format!("unknown op {}", other)),
    }
}

#[test]
fn policy_engine_matches_go() {
    let cases = fixture("cases.jsonl");
    let expected = fixture("expected.jsonl");
    std::panic::set_hook(Box::new(|_| {}));
    let mut fails: Vec<String> = Vec::new();
    let mut total = 0usize;
    for (n, (value, w)) in cases.lines().zip(expected.lines()).enumerate() {
        total += 1;
        let (value, w): (Value, Value) = (serde_json::from_str(value).unwrap(), serde_json::from_str(w).unwrap());
        let test_catch_unwind = catch_unwind(AssertUnwindSafe(|| run_case(&value, &w))).unwrap_or_else(|_| Err("rust panicked".to_string()));
        if let Err(error) = test_catch_unwind {
            let input = string_field(&value, "policy");
            fails.push(format!("case {} ({}): {}\n    input: {}", n + 1, string_field(&value, "op"), error, input.chars().take(300).collect::<String>()));
        }
    }
    let _ = std::panic::take_hook();
    assert_eq!(cases.lines().count(), expected.lines().count(), "cases and expected differ in length");
    if let Some(path) = std::env::var("POLICY_DIFF_REPORT").ok().filter(|item| !item.is_empty()) {
        std::fs::write(path, fails.join("\n")).unwrap();
    }
    let show: usize = std::env::var("POLICY_DIFF_SHOW").ok().and_then(|other_value| other_value.parse().ok()).unwrap_or(25);
    for f in fails.iter().take(show) {
        eprintln!("{}", f);
    }
    assert!(fails.is_empty(), "{} of {} cases differ from the Go engine", fails.len(), total);
}
