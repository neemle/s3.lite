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

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default()
}

fn cond_map(v: Option<&Value>) -> HashMap<String, Vec<String>> {
    let mut m = HashMap::new();
    if let Some(Value::Object(o)) = v {
        for (k, values) in o {
            m.insert(k.clone(), strings(values));
        }
    }
    m
}

fn args_of(v: &Value) -> pol::Args {
    let claims: HashMap<String, Value> = match v.get("claims") {
        Some(Value::Object(o)) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        _ => HashMap::new(),
    };
    pol::Args {
        account_name: s(v, "account").to_string(),
        groups: strings(v.get("groups").unwrap_or(&Value::Null)),
        action: pol::Action::from(s(v, "action")),
        original_action: pol::Action::from(s(v, "originalAction")),
        bucket_name: s(v, "bucket").to_string(),
        condition_values: cond_map(v.get("conditions")),
        is_owner: v.get("owner").and_then(serde_json::Value::as_bool).unwrap_or(false),
        object_name: s(v, "object").to_string(),
        claims: claims,
        deny_only: v.get("denyOnly").and_then(serde_json::Value::as_bool).unwrap_or(false),
    }
}

fn bp_args_of(v: &Value) -> pol::BucketPolicyArgs {
    pol::BucketPolicyArgs {
        account_name: s(v, "account").to_string(),
        groups: strings(v.get("groups").unwrap_or(&Value::Null)),
        action: pol::Action::from(s(v, "action")),
        bucket_name: s(v, "bucket").to_string(),
        condition_values: cond_map(v.get("conditions")),
        is_owner: v.get("owner").and_then(serde_json::Value::as_bool).unwrap_or(false),
        object_name: s(v, "object").to_string(),
    }
}

/// outcome - "ok" or "err:<text>".
fn outcome<T>(r: &anyhow::Result<T>) -> String {
    match r {
        Ok(_) => "ok".to_string(),
        Err(e) => format!("err:{}", e),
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
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect(),
        Value::String(x) => vec![x.as_str()],
        _ => return Err(format!("{}: no expected value", what)),
    };
    let got_n = norm_keys(got);
    if alts.iter().any(|a| *a == got || norm_keys(a) == got_n) {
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
        Value::Array(a) => a.iter().collect(),
        one => vec![one],
    };
    let ok = alts.iter().any(|w| match (w, got) {
        (Value::Bool(w), Some(g)) => *w == g,
        (Value::String(p), None) => p == "panic",
        // Go indexes the first request value of a policy variable and panics on an empty list; the Rust engine
        // treats an empty list as "no replacement" instead (tests/it/panics.rs), so any decision is acceptable here.
        (Value::String(p), Some(_)) => p == "panic",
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
    for (i, (w, g)) in w.iter().zip(got).enumerate() {
        decision(w, g, what, i)?;
    }
    Ok(())
}

// ---- canonical JSON ----

fn go_text(v: &Value) -> String {
    match v {
        Value::String(x) => {
            let mut out = String::new();
            pol::marshal_string(x, &mut out);
            out
        }
        other => other.to_string(),
    }
}

fn canon(v: Value, key: &str, in_cond: bool) -> Value {
    match v {
        Value::Object(m) => {
            let m = m.into_iter().map(|(k, e)| {
                let c = canon(e, &k, in_cond || k == "Condition");
                (k, c)
            });
            Value::Object(m.collect())
        }
        Value::Array(a) => {
            let mut a: Vec<Value> = a.into_iter().map(|e| canon(e, key, in_cond)).collect();
            if matches!(key, "Action" | "NotAction" | "Resource" | "NotResource" | "AWS") || in_cond {
                a.sort_by_key(go_text);
            }
            Value::Array(a)
        }
        other => other,
    }
}

/// canon_policy - the canonical form with an empty Statement list taken as null.
fn canon_policy(v: Value) -> Value {
    let mut c = canon(v, "", false);
    if let Value::Object(m) = &mut c
        && let Some(Value::Array(a)) = m.get("Statement")
            && a.is_empty() {
                m.insert("Statement".to_string(), Value::Null);
            }
    c
}

fn check_marshal(want: &Value, got: anyhow::Result<Vec<u8>>) -> Res {
    let errs = strings(&want["marshalErr"]);
    let alts: Vec<Value> = want["json"].as_array().cloned().unwrap_or_default();
    let bytes = match got {
        Ok(b) => b,
        Err(e) if errs.contains(&e.to_string()) => return Ok(()),
        Err(e) => return Err(format!("marshal error: rust {:?}, go errors {:?} / encodings {}", e.to_string(), errs, alts.len())),
    };
    let text = String::from_utf8_lossy(&bytes).to_string();
    let parsed: Value = serde_json::from_str(&text).map_err(|e| format!("marshal: rust output is not JSON: {} ({})", e, text))?;
    let parsed = canon_policy(parsed);
    if !alts.iter().any(|a| canon_policy(a.clone()) == parsed) {
        return Err(format!("marshal: rust {}, go {:?}", text, alts));
    }
    if let Some(raw) = want.get("raw").and_then(|x| x.as_str())
        && !raw.contains("\"Statement\":[]") && raw != text {
            return Err(format!("marshal bytes: rust {}, go {}", text, raw));
        }
    Ok(())
}

// ---- ops ----

fn op_policy(c: &Value, w: &Value) -> Res {
    let text = s(c, "policy");
    expect_one_of("ParseConfig", &outcome(&pol::parse_config(text.as_bytes())), &w["cfg"])?;
    expect_one_of("ParseConfigStrict", &outcome(&pol::parse_config_strict(text.as_bytes())), &w["strict"])?;
    let p = match pol::Policy::unmarshal_json(text.as_bytes()) {
        Ok(p) => {
            expect_one_of("Unmarshal", "ok", &w["unm"])?;
            p
        }
        Err(e) => return expect_one_of("Unmarshal", &format!("err:{}", e), &w["unm"]),
    };
    expect_one_of("Validate", &outcome(&p.ensure_valid()), &w["validate"])?;
    expect_one_of("ValidateStrict", &outcome(&p.validate_strict()), &w["validateStrict"])?;
    check_marshal(w, p.marshal_json())?;
    if w["empty"].as_bool() != Some(p.is_blank()) || w["hasDeny"].as_bool() != Some(p.has_deny_statement()) {
        return Err("IsEmpty / HasDenyStatement differ".to_string());
    }
    let args: Vec<Option<bool>> = c["args"].as_array().unwrap().iter().map(|a| guard(|| p.is_allowed(&args_of(a)))).collect();
    check_decisions("IsAllowed", &w["allowed"], args)?;
    if let Some(r) = c["actions"].as_array().and_then(|a| a.first()).and_then(|x| x.as_str())
        && w["matchResource"].as_bool() != Some(p.match_resource(r)) {
            return Err("MatchResource differs".to_string());
        }
    if let Some(af) = c.get("actionsFor").filter(|x| !x.is_null()) {
        check_allowed_actions(af, &p, &w["allowedActions"])?;
    }
    Ok(())
}

fn check_allowed_actions(af: &Value, p: &pol::Policy, want: &Value) -> Res {
    let got = guard(|| p.is_allowed_actions(s(af, "bucket"), s(af, "object"), &cond_map(af.get("cond"))));
    let text = match got {
        Some(set) => set.iter().map(|a| a.0).collect::<Vec<_>>().join(","),
        None => "panic".to_string(),
    };
    expect_one_of("IsAllowedActions", &text, want).map_err(|e| e.chars().take(600).collect::<String>())
}

fn op_merge(c: &Value, w: &Value) -> Res {
    let mut ps = Vec::new();
    for t in c["policies"].as_array().unwrap() {
        match pol::Policy::unmarshal_json(t.as_str().unwrap().as_bytes()) {
            Ok(p) => ps.push(p),
            Err(e) => return expect_one_of("Unmarshal", &format!("err:{}", e), &w["unm"]),
        }
    }
    let merged = pol::merge_all_policies(&ps);
    check_marshal(w, merged.marshal_json())?;
    let args = c["args"].as_array().unwrap();
    let got: Vec<Option<bool>> = args.iter().map(|a| guard(|| merged.is_allowed(&args_of(a)))).collect();
    check_decisions("merged IsAllowed", &w["allowed"], got)?;
    let got: Vec<Option<bool>> = args.iter().map(|a| guard(|| pol::is_allowed_serial(&ps, &args_of(a)))).collect();
    check_decisions("IsAllowedSerial", &w["serial"], got)
}

fn op_bucketpolicy(c: &Value, w: &Value) -> Res {
    let text = s(c, "policy");
    let bucket = s(c, "bucket");
    expect_one_of("ParseBucketPolicyConfig", &outcome(&pol::parse_bucket_policy_config(text.as_bytes(), bucket)), &w["cfg"])?;
    let p = match pol::BucketPolicy::unmarshal_json(text.as_bytes()) {
        Ok(p) => {
            expect_one_of("Unmarshal", "ok", &w["unm"])?;
            p
        }
        Err(e) => return expect_one_of("Unmarshal", &format!("err:{}", e), &w["unm"]),
    };
    expect_one_of("Validate", &outcome(&p.ensure_valid(bucket)), &w["validate"])?;
    check_marshal(w, p.marshal_json())?;
    let args: Vec<Option<bool>> = c["args"].as_array().unwrap().iter().map(|a| guard(|| p.is_allowed(&bp_args_of(a)))).collect();
    check_decisions("BucketPolicy.IsAllowed", &w["allowed"], args)
}

fn op_wildcard(c: &Value, w: &Value) -> Res {
    let pairs = c["pairs"].as_array().unwrap();
    let res = w["res"].as_array().unwrap();
    for (i, (p, r)) in pairs.iter().zip(res).enumerate() {
        let (pat, txt) = (p[0].as_str().unwrap(), p[1].as_str().unwrap());
        let got = [
            s3lite_kernel::domain::kernel::wildcard::match_(pat, txt),
            s3lite_kernel::domain::kernel::wildcard::match_simple(pat, txt),
            s3lite_kernel::domain::kernel::wildcard::match_as_pattern_prefix(pat, txt),
            s3lite_kernel::domain::kernel::wildcard::has(pat),
        ];
        let want: Vec<bool> = r.as_array().unwrap().iter().map(|x| x.as_bool().unwrap()).collect();
        if want != got {
            return Err(format!("wildcard #{} pattern {:?} text {:?}: rust {:?}, go {:?}", i, pat, txt, got, want));
        }
    }
    Ok(())
}

fn op_claims(c: &Value, w: &Value) -> Res {
    let claims: HashMap<String, Value> = match &c["claims"] {
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        _ => HashMap::new(),
    };
    let (set, ok) = pol::get_values_from_claims(&claims, s(c, "name"));
    let got: Vec<String> = set.to_slice();
    if got != strings(&w["set"]) || Some(ok) != w["ok"].as_bool() {
        return Err(format!("claims {}: rust {:?}/{}, go {}/{}", c["claims"], got, ok, w["set"], w["ok"]));
    }
    Ok(())
}

fn op_resource(c: &Value, w: &Value) -> Res {
    let r = match pol::parse_resource(s(c, "policy")) {
        Ok(r) => r,
        Err(e) => return expect_one_of("ParseResource", &format!("err:{}", e), &w["parse"]),
    };
    expect_one_of("ParseResource", "ok", &w["parse"])?;
    let bucket = s(c, "bucket");
    let facts = [
        ("type", Value::from(r.type_.0)),
        ("pattern", Value::from(r.pattern.clone())),
        ("valid", Value::from(r.is_valid())),
        ("bare", Value::from(r.is_bare_arn())),
        ("string", Value::from(r.string())),
    ];
    for (k, v) in facts {
        if w[k] != v {
            return Err(format!("resource {:?} {}: rust {}, go {}", s(c, "policy"), k, v, w[k]));
        }
    }
    expect_one_of("Resource.ValidateBucket", &outcome(&r.validate_bucket(bucket)), &w["validateBucket"])?;
    let cv = cond_map(c.get("cond"));
    let got: Vec<Option<bool>> = c["actions"].as_array().unwrap().iter().map(|a| guard(|| r.match_(a.as_str().unwrap(), &cv))).collect();
    check_decisions(&format!("Resource {:?} Match", s(c, "policy")), &w["match"], got)
}

fn op_probe(c: &Value, w: &Value) -> Res {
    let rows = w["rows"].as_array().unwrap();
    for (name, row) in c["actions"].as_array().unwrap().iter().zip(rows) {
        let name = name.as_str().unwrap();
        let a = pol::Action::from(name);
        let keys: Vec<String> = pol::IAM_ACTION_CONDITION_KEY_MAP.lookup(a).iter().map(s3lite_policy::domain::policy::condition::Key::string).collect();
        let got = [
            ("valid", a.is_valid()),
            ("object", a.is_object_action()),
            ("admin", pol::AdminAction::from(name).is_valid()),
            ("adminRes", pol::AdminAction::from(name).has_resource()),
            ("kms", pol::kms_action_is_valid(name)),
            ("sts", pol::STSAction(a).is_valid()),
            ("table", pol::TableAction(a).is_valid()),
            ("vectors", pol::VectorsAction(a).is_valid()),
        ];
        for (k, v) in got {
            if row[k].as_bool() != Some(v) {
                return Err(format!("probe {:?} {}: rust {}, go {}", name, k, v, row[k]));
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

fn names<T: ToString>(v: impl IntoIterator<Item = T>) -> Vec<String> {
    let mut v: Vec<String> = v.into_iter().map(|x| x.to_string()).collect();
    v.sort();
    v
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
    for (a, keys) in want {
        let mut g = got[a].clone();
        g.sort();
        same(&format!("{} keys of {}", what, a), g, keys)?;
    }
    Ok(())
}

fn keyset_strings(k: condition::KeySet) -> Vec<String> {
    k.iter().map(s3lite_policy::domain::policy::condition::Key::string).collect()
}

fn op_static(w: &Value) -> Res {
    same("SupportedActions", names(pol::supported_actions().iter().map(|a| a.0)), &w["supportedActions"])?;
    same("SupportedObjectActions", names(pol::supported_object_actions().iter().map(|a| a.0)), &w["supportedObjectActions"])?;
    same("SupportedAdminActions", names(pol::supported_admin_actions().iter().map(|a| a.0)), &w["supportedAdminActions"])?;
    same("AdminActionsWithResource", names(pol::admin_actions_with_resource().iter().map(|a| a.0)), &w["adminActionsWithResource"])?;
    same("SupportedTableActions", names(pol::supported_table_actions().iter().map(|a| a.0)), &w["supportedTableActions"])?;
    same("SupportedVectorsActions", names(pol::supported_vectors_actions().iter().map(|a| a.0)), &w["supportedVectorsActions"])?;
    same("supportedKMSActions", names(pol::supported_kms_actions().iter().map(|a| a.0)), &w["kmsActions"])?;
    same("supportedSTSActions", names(pol::supported_sts_actions().iter().map(|a| a.0)), &w["stsActions"])?;
    let ordered = |v: &Vec<condition::KeyName>| v.iter().map(s3lite_policy::domain::policy::condition::KeyName::string).collect::<Vec<_>>();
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
    let iam: BTreeMap<String, Vec<String>> = pol::IAM_ACTION_CONDITION_KEY_MAP.0.iter().map(|(a, k)| (a.0.to_string(), names(keyset_strings(k.clone())))).collect();
    key_map("IAMActionConditionKeyMap", iam, &w["iamKeyMap"])?;
    let vec: BTreeMap<String, Vec<String>> = pol::VECTORS_ACTION_CONDITION_KEY_MAP.iter().map(|(a, k)| (a.0.to_string(), names(keyset_strings(k.clone())))).collect();
    key_map("VectorsActionConditionKeyMap", vec, &w["vectorsKeyMap"])?;
    let table: BTreeMap<String, Vec<String>> = pol::supported_table_actions().iter().map(|a| (a.0.to_string(), names(keyset_strings(pol::table_action_keys(*a))))).collect();
    key_map("tableActionConditionKeyMap", table, &w["tableKeyMap"])?;
    let admin: BTreeMap<String, Vec<String>> = pol::supported_admin_actions().iter().map(|a| (a.0.to_string(), names(keyset_strings(pol::admin_action_keys(a.0))))).collect();
    key_map("adminActionConditionKeyMap", admin, &w["adminKeyMap"])?;
    let sts: BTreeMap<String, Vec<String>> = pol::supported_sts_actions().iter().map(|a| (a.0.to_string(), names(keyset_strings(pol::sts_action_keys(a.0))))).collect();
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
    for (k, v) in facts {
        if s(w, k) != v {
            return Err(format!("{}: rust {:?}, go {:?}", k, v, s(w, k)));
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
    let mut universe: Vec<pol::Action> = pol::supported_actions();
    universe.extend(pol::supported_table_actions());
    for (k, implied) in w["implicitActions"].as_object().unwrap() {
        let set = pol::new_action_set(pol::Action::from(k.as_str()));
        let implied = strings(implied);
        for a in universe.iter() {
            let want = a.0 == k || pol::Action::from(k.as_str()).match_(*a) || implied.iter().any(|i| i == a.0);
            if set.match_(*a) != want {
                return Err(format!("implicit actions of {}: {} rust {}, go {}", k, a.0, !want, want));
            }
        }
    }
    Ok(())
}

fn op_static_canned(w: &Value) -> Res {
    let canned = w["canned"].as_array().unwrap();
    let rust = &*pol::DEFAULT_POLICIES;
    let want_names: Vec<String> = canned.iter().map(|c| s(c, "name").to_string()).collect();
    let got_names: Vec<String> = rust.iter().map(|d| d.name.clone()).collect();
    if want_names != got_names {
        return Err(format!("DefaultPolicies names: rust {:?}, go {:?}", got_names, want_names));
    }
    for (c, d) in canned.iter().zip(rust.iter()) {
        let wrap = serde_json::json!({ "json": c["json"], "marshalErr": c["err"] });
        check_marshal(&wrap, d.definition.marshal_json()).map_err(|e| format!("canned policy {}: {}", d.name, e))?;
    }
    Ok(())
}

fn op_sprint(c: &Value, w: &Value) -> Res {
    let want = strings(&w["res"]);
    for (i, t) in c["actions"].as_array().unwrap().iter().enumerate() {
        let got = pol::unmarshal_node(t.as_str().unwrap().as_bytes()).map(|n| pol::sprint_node(&n)).unwrap_or_else(|e| format!("err:{}", e));
        if got != want[i] {
            return Err(format!("sprint {:?}: rust {:?}, go {:?}", t, got, want[i]));
        }
    }
    Ok(())
}

fn run_case(c: &Value, w: &Value) -> Res {
    match s(c, "op") {
        "policy" => op_policy(c, w),
        "merge" => op_merge(c, w),
        "bucketpolicy" => op_bucketpolicy(c, w),
        "wildcard" => op_wildcard(c, w),
        "claims" => op_claims(c, w),
        "resource" => op_resource(c, w),
        "probe" => op_probe(c, w),
        "static" => op_static(w),
        "sprint" => op_sprint(c, w),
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
    for (n, (c, w)) in cases.lines().zip(expected.lines()).enumerate() {
        total += 1;
        let (c, w): (Value, Value) = (serde_json::from_str(c).unwrap(), serde_json::from_str(w).unwrap());
        let r = catch_unwind(AssertUnwindSafe(|| run_case(&c, &w))).unwrap_or_else(|_| Err("rust panicked".to_string()));
        if let Err(e) = r {
            let input = s(&c, "policy");
            fails.push(format!("case {} ({}): {}\n    input: {}", n + 1, s(&c, "op"), e, input.chars().take(300).collect::<String>()));
        }
    }
    let _ = std::panic::take_hook();
    assert_eq!(cases.lines().count(), expected.lines().count(), "cases and expected differ in length");
    if let Some(path) = std::env::var("POLICY_DIFF_REPORT").ok().filter(|p| !p.is_empty()) {
        std::fs::write(path, fails.join("\n")).unwrap();
    }
    let show: usize = std::env::var("POLICY_DIFF_SHOW").ok().and_then(|v| v.parse().ok()).unwrap_or(25);
    for f in fails.iter().take(show) {
        eprintln!("{}", f);
    }
    assert!(fails.is_empty(), "{} of {} cases differ from the Go engine", fails.len(), total);
}
