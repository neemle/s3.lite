//! Policy and Args: evaluation, merging, claims, canned policies and document parsing.
use crate::common::{args, args_cv, cv, policy, reject};
use s3lite_policy::domain::policy::*;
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
    let mut a = args(PUT_OBJECT_ACTION, "b", "o");
    a.is_owner = true;
    assert_eq!(read.decide(&a), AllowDecision, "the owner is allowed by default");
    a.deny_only = true;
    assert_eq!(read.decide(&a), AllowDecision);
    let mut b = args(PUT_OBJECT_ACTION, "b", "o");
    b.deny_only = true;
    assert_eq!(read.decide(&b), AllowDecision, "deny-only requests only look at Deny statements");
    // an explicit Deny beats ownership and deny-only
    let deny = policy(DENY_SECRET);
    let mut c = args(GET_OBJECT_ACTION, "b", "secret/x");
    c.is_owner = true;
    assert_eq!(deny.decide(&c), DenyDecision);
    c.is_owner = false;
    c.deny_only = true;
    assert_eq!(deny.decide(&c), DenyDecision);
}

#[test]
fn serial_and_parallel_evaluation_agree() {
    let policies = vec![policy(READ_B), policy(WRITE_B), policy(DENY_SECRET)];
    for (action, object, want) in [
        (GET_OBJECT_ACTION, "o", true),
        (PUT_OBJECT_ACTION, "o", true),
        (GET_OBJECT_ACTION, "secret/o", false),
        (DELETE_OBJECT_ACTION, "o", false),
    ] {
        let a = args(action, "b", object);
        assert_eq!(is_allowed_serial(&policies, &a), want, "serial {action} {object}");
        assert_eq!(is_allowed_par(&policies, &a), want, "parallel {action} {object}");
    }
    let a = args(GET_OBJECT_ACTION, "b", "o");
    assert!(!is_allowed_serial(&[], &a));
    assert!(!is_allowed_par(&[], &a));
    assert!(is_allowed_par(&policies[..1], &a), "a single policy is evaluated directly");
    assert!(!is_allowed_par(&policies[1..2], &a));
}

#[test]
fn policy_predicates() {
    let read = policy(READ_B);
    assert!(!read.is_blank());
    assert!(Policy::default().is_blank());
    assert!(!read.has_deny_statement());
    assert!(policy(DENY_SECRET).has_deny_statement());
    assert!(read.match_resource("b/object"));
    assert!(!read.match_resource("c/object"));
    assert!(read.ensure_valid().is_ok());
    assert!(read.validate_strict().is_ok());
    assert_eq!(read.duplicate(), read);
}

#[test]
fn version_is_validated() {
    let mut p = policy(READ_B);
    p.version = "2008-10-17".to_string();
    assert_eq!(p.ensure_valid().unwrap_err().to_string(), "invalid version '2008-10-17'");
    assert_eq!(p.validate_strict().unwrap_err().to_string(), "invalid version '2008-10-17'");
    p.version = String::new();
    assert!(p.ensure_valid().is_ok(), "an empty version is accepted");
    assert!(p.validate_strict().is_ok());
}

#[test]
fn equality_considers_id_version_and_statements() {
    let a = policy(READ_B);
    let mut b = a.clone();
    assert!(a.equals(&b));
    b.id = ID::from("other");
    assert!(!a.equals(&b));
    let mut c = a.clone();
    c.version = String::new();
    assert!(!a.equals(&c));
    assert!(!a.equals(&policy(WRITE_B)));
    let mut d = a.clone();
    d.statements.push(d.statements[0].clone());
    assert!(!a.equals(&d), "different statement counts");
}

#[test]
fn drop_duplicate_statements_keeps_the_first() {
    let mut p = policy(READ_B);
    p.statements.push(p.statements[0].clone());
    p.statements.push(policy(WRITE_B).statements[0].clone());
    p.statements.push(p.statements[1].clone());
    p.remove_duplicate_statements();
    assert_eq!(p.statements.len(), 2);
    let mut q = policy(READ_B);
    q.statements.push(q.statements[0].clone());
    q.drop_duplicate_statements();
    assert_eq!(q.statements.len(), 1);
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
    let m = merge_all_policies([no_version, write]);
    assert_eq!(m.version, DEFAULT_VERSION);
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
fn args_expose_policies_and_the_role_arn_from_claims() {
    let mut a = args(GET_OBJECT_ACTION, "b", "o");
    a.claims.insert(POLICY_NAME.to_string(), json!("readonly,writeonly"));
    a.claims.insert("roleArn".to_string(), json!("arn:aws:iam::1:role/r"));
    let (policies, ok) = a.get_policies(POLICY_NAME);
    assert!(ok);
    assert_eq!(policies.to_slice(), vec!["readonly", "writeonly"]);
    assert_eq!(a.get_role_arn(), "arn:aws:iam::1:role/r");
    assert_eq!(args(GET_OBJECT_ACTION, "b", "o").get_role_arn(), "");
    a.claims.insert("roleArn".to_string(), json!(12));
    assert_eq!(a.get_role_arn(), "", "a non-string role ARN is ignored");
    assert_eq!(SESSION_POLICY_NAME, "sessionPolicy");
}

#[test]
fn args_serialise_with_the_go_field_names() {
    let mut a = args_cv(GET_OBJECT_ACTION, "b", "o", cv(&[("username", &["al"])]));
    a.account_name = "acct".into();
    a.groups = vec!["g1".into()];
    a.original_action = PUT_OBJECT_ACTION;
    a.is_owner = true;
    a.deny_only = true;
    a.claims.insert("k".into(), json!("v"));
    let v = serde_json::to_value(&a).unwrap();
    assert_eq!(
        v,
        json!({
            "account": "acct", "groups": ["g1"], "action": "s3:GetObject", "originalAction": "s3:PutObject",
            "bucket": "b", "conditions": {"username": ["al"]}, "owner": true, "object": "o",
            "claims": {"k": "v"}, "denyOnly": true
        })
    );
}

#[test]
fn is_allowed_actions_lists_what_the_policy_grants() {
    let read = policy(READ_B);
    let granted = read.is_allowed_actions("b", "o", &cv(&[]));
    assert!(granted.includes(GET_OBJECT_ACTION));
    assert!(!granted.includes(PUT_OBJECT_ACTION));
    assert!(!granted.includes(Action("admin:Heal")));
    // admin and KMS actions are reported through the same Action type
    let canned = DEFAULT_POLICIES.iter().find(|p| p.name == "consoleAdmin").expect("canned consoleAdmin");
    let granted = canned.definition.is_allowed_actions("", "", &cv(&[]));
    assert!(granted.includes(Action("admin:Heal")));
    assert!(granted.includes(Action("kms:CreateKey")));
    // self-service admin actions are implicitly granted to deny-only evaluation
    let deny_only = policy(DENY_SECRET).is_allowed_actions("b", "o", &cv(&[]));
    assert!(deny_only.includes(Action("admin:CreateServiceAccount")));
    assert!(deny_only.includes(Action("admin:ChangeMyPassword")));
    assert!(!deny_only.includes(Action("admin:Heal")));
}

#[test]
fn canned_policies_are_valid_and_behave() {
    let names: Vec<&str> = DEFAULT_POLICIES.iter().map(|p| p.name.as_str()).collect();
    for expected in ["readwrite", "readonly", "writeonly", "diagnostics", "consoleAdmin", "tablesAdmin", "iamAdmin", "infraAdmin"] {
        assert!(names.contains(&expected), "missing canned policy {expected}: {names:?}");
    }
    for p in DEFAULT_POLICIES.iter() {
        assert!(p.definition.ensure_valid().is_ok(), "{} must validate: {:?}", p.name, p.definition.ensure_valid());
        assert_eq!(p.definition.version, DEFAULT_VERSION);
    }
    let get = |n: &str| DEFAULT_POLICIES.iter().find(|p| p.name == n).unwrap().definition.clone();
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
    let p = parse_config(READ_B.as_bytes()).unwrap();
    assert_eq!(p.statements.len(), 1);
    assert_eq!(p.version, DEFAULT_VERSION);
    // duplicates collapse and the ID survives
    let dup = r#"{"ID":"pid","Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::b/*"},
        {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    let p = policy(dup);
    assert_eq!(p.id, "pid");
    assert_eq!(p.statements.len(), 1);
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
