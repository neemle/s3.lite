use s3lite_policy::domain::policy as pol;
use serde_json::Value;
use s3lite_policy::domain::policy::condition;
use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use crate::go_diff::args_canon::{bp_args_of, check_decisions, check_marshal, cond_map, expect_one_of, guard, op_merge, op_policy, outcome, string_field, strings};
use crate::go_diff::res::Res;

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

pub(super) fn run_case(value: &Value, w: &Value) -> Res {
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
