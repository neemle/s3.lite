//! Policy and Args: evaluation, merging, claims, canned policies and document parsing.
use crate::it_tests::common::{args, args_cv, cv, policy, reject};
use crate::domain::policy::*;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};

const READ_B: &str = r#"{"Version":"2012-10-17","Statement":[
    {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
const WRITE_B: &str = r#"{"Version":"2012-10-17","Statement":[
    {"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
const DENY_SECRET: &str = r#"{"Version":"2012-10-17","Statement":[
    {"Effect":"Deny","Action":["s3:*"],"Resource":["arn:aws:s3:::b/secret/*"]}]}"#;

#[test]
fn decide_distinguishes_allow_deny_and_no_decision() {
    let read = policy(READ_B);
    assert_eq!(read.decide(&args(GET_OBJECT_ACTION, "b", "o")), AllowDecision);
    assert_eq!(read.decide(&args(PUT_OBJECT_ACTION, "b", "o")), NoDecision);
    let deny = policy(DENY_SECRET);
    assert_eq!(deny.decide(&args(GET_OBJECT_ACTION, "b", "secret/x")), DenyDecision);
    assert_eq!(deny.decide(&args(GET_OBJECT_ACTION, "b", "public/x")), NoDecision);
    assert!(read.is_allowed(&args(GET_OBJECT_ACTION, "b", "o")));
    assert!(!read.is_allowed(&args(PUT_OBJECT_ACTION, "b", "o")));
}

#[test]
fn owner_and_deny_only_requests() {
    let read = policy(READ_B);
    let mut test_args = args(PUT_OBJECT_ACTION, "b", "o");
    test_args.is_owner = true;
    assert_eq!(read.decide(&test_args), AllowDecision, "the owner is allowed by default");
    test_args.deny_only = true;
    assert_eq!(read.decide(&test_args), AllowDecision);
    let mut other_args = args(PUT_OBJECT_ACTION, "b", "o");
    other_args.deny_only = true;
    assert_eq!(read.decide(&other_args), AllowDecision, "deny-only requests only look at Deny statements");
    // an explicit Deny beats ownership and deny-only
    let deny = policy(DENY_SECRET);
    let mut third_args = args(GET_OBJECT_ACTION, "b", "secret/x");
    third_args.is_owner = true;
    assert_eq!(deny.decide(&third_args), DenyDecision);
    third_args.is_owner = false;
    third_args.deny_only = true;
    assert_eq!(deny.decide(&third_args), DenyDecision);
}

#[test]
fn policy_predicates() {
    let read = policy(READ_B);
    assert!(!read.is_blank());
    assert!(Policy::default().is_blank());
    assert!(read.match_resource("b/object"));
    assert!(!read.match_resource("c/object"));
    assert!(read.ensure_valid().is_ok());
    assert!(read.validate_strict().is_ok());
}

#[test]
fn version_is_validated() {
    let mut test_policy = policy(READ_B);
    test_policy.version = "2008-10-17".to_string();
    assert_eq!(test_policy.ensure_valid().unwrap_err().to_string(), "invalid version '2008-10-17'");
    assert_eq!(test_policy.validate_strict().unwrap_err().to_string(), "invalid version '2008-10-17'");
    test_policy.version = String::new();
    assert!(test_policy.ensure_valid().is_ok(), "an empty version is accepted");
    assert!(test_policy.validate_strict().is_ok());
}

#[test]
fn equality_considers_id_version_and_statements() {
    let test_policy = policy(READ_B);
    let mut second = test_policy.clone();
    assert!(test_policy.equals(&second));
    second.id = ID::from("other");
    assert!(!test_policy.equals(&second));
    let mut value = test_policy.clone();
    value.version = String::new();
    assert!(!test_policy.equals(&value));
    assert!(!test_policy.equals(&policy(WRITE_B)));
    let mut data = test_policy.clone();
    data.statements.push(data.statements[0].clone());
    assert!(!test_policy.equals(&data), "different statement counts");
}

#[test]
fn removing_duplicate_statements_keeps_the_first() {
    let mut test_policy = policy(READ_B);
    test_policy.statements.push(test_policy.statements[0].clone());
    test_policy.statements.push(policy(WRITE_B).statements[0].clone());
    test_policy.statements.push(test_policy.statements[1].clone());
    test_policy.remove_duplicate_statements();
    assert_eq!(test_policy.statements.len(), 2);
}

#[test]
fn merging_policies() {
    let read = policy(READ_B);
    let write = policy(WRITE_B);
    let merged = read.merge(&write);
    assert_eq!(merged.statements.len(), 2);
    assert_eq!(merged.version, DEFAULT_VERSION);
    assert!(merged.is_allowed(&args(GET_OBJECT_ACTION, "b", "o")) && merged.is_allowed(&args(PUT_OBJECT_ACTION, "b", "o")));
    assert_eq!(read.merge(&read).statements.len(), 1, "duplicates are dropped");
    // inputs of every accepted shape
    assert_eq!(merge_all_policies(Vec::<Policy>::new()), Policy::default());
    assert_eq!(merge_all_policies([read.clone()]), read);
    assert_eq!(merge_all_policies(vec![read.clone(), write.clone()]).statements.len(), 2);
    let slice: &[Policy] = &[read.clone(), write.clone(), read.clone()];
    assert_eq!(merge_all_policies(slice).statements.len(), 2);
    // the version of the first policy that has one wins
    let mut no_version = read;
    no_version.version = String::new();
    let test_merge_all_policies = merge_all_policies([no_version, write]);
    assert_eq!(test_merge_all_policies.version, DEFAULT_VERSION);
}

#[test]
fn merging_user_and_group_policies_preserves_denials_in_either_order() {
    let user = policy(r#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"}]}"#);
    let group = policy(r#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Deny","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/private/*"}]}"#);

    for combined in [user.merge(&group), group.merge(&user)] {
        assert_eq!(combined.decide(&args(GET_OBJECT_ACTION, "reports", "monthly.csv")), AllowDecision);
        assert_eq!(combined.decide(&args(GET_OBJECT_ACTION, "reports", "private/audit.csv")), DenyDecision);
        assert_eq!(combined.decide(&args(PUT_OBJECT_ACTION, "reports", "monthly.csv")), NoDecision);
    }
}

#[test]
fn claims_lookup_over_the_three_map_types() {
    let mut hm: HashMap<String, serde_json::Value> = HashMap::new();
    hm.insert("policy".into(), json!("a, b ,,c"));
    let (set, ok) = get_values_from_claims(&hm, "policy");
    assert!(ok);
    assert_eq!(set.to_slice(), vec!["a", "b", "c"]);

    let mut bm: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    bm.insert("policy".into(), json!(["x,y", 5, "z", null]));
    let (set, ok) = get_policies_from_claims(&bm, "policy");
    assert!(ok);
    assert_eq!(set.to_slice(), vec!["x", "y", "z"], "non-string array members are skipped");

    let mut jm = serde_json::Map::new();
    jm.insert("policy".into(), json!("only"));
    jm.insert("number".into(), json!(7));
    assert_eq!(get_values_from_claims(&jm, "policy").0.to_slice(), vec!["only"]);
    jm.insert("policy_array".into(), json!(["one,two", 7, " three "]));
    let (values, found) = get_values_from_claims(&jm, "policy_array");
    assert!(found);
    assert_eq!(values.to_slice(), vec!["one".to_string(), "three".to_string(), "two".to_string()]);
    let (set, ok) = get_values_from_claims(&jm, "number");
    assert!(!ok && set.is_blank(), "a number is not a policy list");
    let (set, ok) = get_values_from_claims(&jm, "missing");
    assert!(!ok && set.is_blank());
    // an empty string is a present claim with no values
    jm.insert("empty".into(), json!(" , "));
    let (set, ok) = get_values_from_claims(&jm, "empty");
    assert!(ok && set.is_blank());
}

#[test]
fn strict_unit_resource_set_rejects_an_invalid_s3_resource() {
    let resources = new_resource_set(new_resource("/object"));
    assert_eq!(resources.validate_s3().unwrap_err().to_string(), "invalid resource");
}

#[test]
fn strict_unit_claim_lookup_absence_types_and_borrowed_vec_merge() {
    let absent = HashMap::<String, serde_json::Value>::new();
    let (values, found) = get_values_from_claims(&absent, "policy");
    assert!(!found && values.is_blank());
    let absent_btree = BTreeMap::<String, serde_json::Value>::new();
    let (values, found) = get_values_from_claims(&absent_btree, "policy");
    assert!(!found && values.is_blank());

    let wrong_type = BTreeMap::from([("policy".to_string(), json!(false))]);
    let (values, found) = get_values_from_claims(&wrong_type, "policy");
    assert!(!found && values.is_blank());

    let mixed = serde_json::Map::from_iter([("policy".to_string(), json!([7, false, null]))]);
    let (values, found) = get_values_from_claims(&mixed, "policy");
    assert!(found && values.is_blank(), "a present array with no strings is a present empty claim");
    let mixed_with_text = HashMap::from([("policy".to_string(), json!(["one,two", 7, " three "]))]);
    let (values, found) = get_values_from_claims(&mixed_with_text, "policy");
    assert!(found);
    assert_eq!(values.to_slice(), vec!["one".to_string(), "three".to_string(), "two".to_string()]);

    let inputs = vec![policy(READ_B), policy(WRITE_B)];
    let merged = merge_all_policies(&inputs);
    assert_eq!(merged.statements.len(), 2, "the generic API accepts a borrowed Vec");
}

#[test]
fn args_expose_policies_and_the_role_arn_from_claims() {
    let mut test_args = args(GET_OBJECT_ACTION, "b", "o");
    test_args.claims.insert(POLICY_NAME.to_string(), json!("readonly,writeonly"));
    test_args.claims.insert("roleArn".to_string(), json!("arn:aws:iam::1:role/r"));
    let (policies, ok) = test_args.get_policies(POLICY_NAME);
    assert!(ok);
    assert_eq!(policies.to_slice(), vec!["readonly", "writeonly"]);
    assert_eq!(test_args.get_role_arn(), "arn:aws:iam::1:role/r");
    assert_eq!(args(GET_OBJECT_ACTION, "b", "o").get_role_arn(), "");
    test_args.claims.insert("roleArn".to_string(), json!(12));
    assert_eq!(test_args.get_role_arn(), "", "a non-string role ARN is ignored");
    assert_eq!(SESSION_POLICY_NAME, "sessionPolicy");
}

#[test]
fn args_serialise_with_the_go_field_names() {
    let mut test_args_cv = args_cv(GET_OBJECT_ACTION, "b", "o", cv(&[("username", &["al"])]));
    test_args_cv.account_name = "acct".into();
    test_args_cv.groups = vec!["g1".into()];
    test_args_cv.original_action = PUT_OBJECT_ACTION;
    test_args_cv.is_owner = true;
    test_args_cv.deny_only = true;
    test_args_cv.claims.insert("k".into(), json!("v"));
    let value = serde_json::to_value(&test_args_cv).unwrap();
    assert_eq!(
        value,
        json!({
            "account": "acct", "groups": ["g1"], "action": "s3:GetObject", "originalAction": "s3:PutObject",
            "bucket": "b", "conditions": {"username": ["al"]}, "owner": true, "object": "o",
            "claims": {"k": "v"}, "denyOnly": true
        })
    );
}

#[test]
fn canned_policies_are_valid_and_behave() {
    let names: Vec<&str> = DEFAULT_POLICIES.iter().map(|part| part.name.as_str()).collect();
    for expected in ["readwrite", "readonly", "writeonly", "diagnostics", "consoleAdmin", "tablesAdmin", "iamAdmin", "infraAdmin"] {
        assert!(names.contains(&expected), "missing canned policy {expected}: {names:?}");
    }
    for part in DEFAULT_POLICIES.iter() {
        assert!(part.definition.ensure_valid().is_ok(), "{} must validate: {:?}", part.name, part.definition.ensure_valid());
        assert_eq!(part.definition.version, DEFAULT_VERSION);
    }
    let get = |n: &str| DEFAULT_POLICIES.iter().find(|part| part.name == n).unwrap().definition.clone();
    let readonly = get("readonly");
    assert!(readonly.is_allowed(&args(GET_OBJECT_ACTION, "any", "o")));
    assert!(!readonly.is_allowed(&args(PUT_OBJECT_ACTION, "any", "o")));
    let writeonly = get("writeonly");
    assert!(writeonly.is_allowed(&args(PUT_OBJECT_ACTION, "any", "o")));
    assert!(!writeonly.is_allowed(&args(GET_OBJECT_ACTION, "any", "o")));
    let readwrite = get("readwrite");
    assert!(readwrite.is_allowed(&args(DELETE_OBJECT_ACTION, "any", "o")));
    let console_readonly = get("consolereadonly");
    assert!(console_readonly.is_allowed(&args(LIST_BUCKET_ACTION, "any", "")));
}

#[test]
fn parse_config_accepts_and_validates() {
    let part = parse_config(READ_B.as_bytes()).unwrap();
    assert_eq!(part.statements.len(), 1);
    assert_eq!(part.version, DEFAULT_VERSION);
    // duplicates collapse and the ID survives
    let dup = r#"{"ID":"pid","Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::b/*"},
        {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    let part = policy(dup);
    assert_eq!(part.id, "pid");
    assert_eq!(part.statements.len(), 1);
}

#[test]
fn parse_config_error_messages() {
    assert_eq!(reject(""), "EOF");
    assert_eq!(reject("   "), "EOF");
    assert_eq!(reject("{"), "unexpected EOF");
    assert_eq!(reject("nope"), "invalid character 'o' in literal null (expecting 'u')");
    assert_eq!(reject(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"]}]}"#), "Resource must not be empty");
    assert_eq!(reject(r#"{"Version":"1999-01-01","Statement":[]}"#), "invalid version '1999-01-01'");
    assert!(reject(r#"{"Statement":{"Effect":"Allow"}}"#).starts_with("json: cannot unmarshal object into Go struct field"));
}

#[test]
fn parse_config_reports_reader_failures() {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("disk gone"))
        }
    }
    assert_eq!(parse_config(Broken).unwrap_err().to_string(), "disk gone");
    assert_eq!(parse_config_strict(Broken).unwrap_err().to_string(), "disk gone");
    assert_eq!(parse_bucket_policy_config(Broken, "b").unwrap_err().to_string(), "disk gone");
}

#[test]
fn parse_config_strict_is_stricter() {
    let ok = parse_config_strict(READ_B.as_bytes()).unwrap();
    assert_eq!(ok.statements.len(), 1);
    assert!(parse_config_strict(format!("\n\t{READ_B}\r\n").as_bytes()).is_ok(), "surrounding space is trimmed");
    for bad in ["", "   ", "[]", "\"x\"", "null", "{} {}", r#"{"Statement":[]} trailing"#, "{"] {
        assert_eq!(
            parse_config_strict(bad.as_bytes()).unwrap_err().to_string(),
            "policy document must be a JSON object",
            "input {bad:?}"
        );
    }
    let unknown = r#"{"Version":"2012-10-17","Foo":1,"Statement":[
        {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    assert!(parse_config(unknown.as_bytes()).is_ok(), "the lenient parser ignores unknown fields");
    assert_eq!(parse_config_strict(unknown.as_bytes()).unwrap_err().to_string(), "json: unknown field \"Foo\"");
    let bare = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::"]}]}"#;
    assert!(parse_config(bare.as_bytes()).is_ok());
    assert!(parse_config_strict(bare.as_bytes()).unwrap_err().to_string().contains("an ARN prefix with no resource"));
    let dup = r#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]},
        {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    assert_eq!(parse_config_strict(dup.as_bytes()).unwrap().statements.len(), 1);
    let bad_type = r#"{"Version":1,"Statement":[]}"#;
    assert!(parse_config_strict(bad_type.as_bytes()).unwrap_err().to_string().contains("cannot unmarshal number"));
}
