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
    assert_eq!(read.Decide(&args(GetObjectAction, "b", "o")), AllowDecision);
    assert_eq!(read.Decide(&args(PutObjectAction, "b", "o")), NoDecision);
    let deny = policy(DENY_SECRET);
    assert_eq!(deny.Decide(&args(GetObjectAction, "b", "secret/x")), DenyDecision);
    assert_eq!(deny.Decide(&args(GetObjectAction, "b", "public/x")), NoDecision);
    assert!(read.IsAllowed(&args(GetObjectAction, "b", "o")));
    assert!(!read.IsAllowed(&args(PutObjectAction, "b", "o")));
}

#[test]
fn owner_and_deny_only_requests() {
    let read = policy(READ_B);
    let mut a = args(PutObjectAction, "b", "o");
    a.IsOwner = true;
    assert_eq!(read.Decide(&a), AllowDecision, "the owner is allowed by default");
    a.DenyOnly = true;
    assert_eq!(read.Decide(&a), AllowDecision);
    let mut b = args(PutObjectAction, "b", "o");
    b.DenyOnly = true;
    assert_eq!(read.Decide(&b), AllowDecision, "deny-only requests only look at Deny statements");
    // an explicit Deny beats ownership and deny-only
    let deny = policy(DENY_SECRET);
    let mut c = args(GetObjectAction, "b", "secret/x");
    c.IsOwner = true;
    assert_eq!(deny.Decide(&c), DenyDecision);
    c.IsOwner = false;
    c.DenyOnly = true;
    assert_eq!(deny.Decide(&c), DenyDecision);
}

#[test]
fn serial_and_parallel_evaluation_agree() {
    let policies = vec![policy(READ_B), policy(WRITE_B), policy(DENY_SECRET)];
    for (action, object, want) in [
        (GetObjectAction, "o", true),
        (PutObjectAction, "o", true),
        (GetObjectAction, "secret/o", false),
        (DeleteObjectAction, "o", false),
    ] {
        let a = args(action, "b", object);
        assert_eq!(IsAllowedSerial(&policies, &a), want, "serial {action} {object}");
        assert_eq!(IsAllowedPar(&policies, &a), want, "parallel {action} {object}");
    }
    let a = args(GetObjectAction, "b", "o");
    assert!(!IsAllowedSerial(&[], &a));
    assert!(!IsAllowedPar(&[], &a));
    assert!(IsAllowedPar(&policies[..1], &a), "a single policy is evaluated directly");
    assert!(!IsAllowedPar(&policies[1..2], &a));
}

#[test]
fn policy_predicates() {
    let read = policy(READ_B);
    assert!(!read.IsEmpty());
    assert!(Policy::default().IsEmpty());
    assert!(!read.HasDenyStatement());
    assert!(policy(DENY_SECRET).HasDenyStatement());
    assert!(read.MatchResource("b/object"));
    assert!(!read.MatchResource("c/object"));
    assert!(read.Validate().is_ok());
    assert!(read.ValidateStrict().is_ok());
    assert_eq!(read.Clone(), read);
}

#[test]
fn version_is_validated() {
    let mut p = policy(READ_B);
    p.Version = "2008-10-17".to_string();
    assert_eq!(p.Validate().unwrap_err().to_string(), "invalid version '2008-10-17'");
    assert_eq!(p.ValidateStrict().unwrap_err().to_string(), "invalid version '2008-10-17'");
    p.Version = String::new();
    assert!(p.Validate().is_ok(), "an empty version is accepted");
    assert!(p.ValidateStrict().is_ok());
}

#[test]
fn equality_considers_id_version_and_statements() {
    let a = policy(READ_B);
    let mut b = a.clone();
    assert!(a.Equals(&b));
    b.ID = ID::from("other");
    assert!(!a.Equals(&b));
    let mut c = a.clone();
    c.Version = String::new();
    assert!(!a.Equals(&c));
    assert!(!a.Equals(&policy(WRITE_B)));
    let mut d = a.clone();
    d.Statements.push(d.Statements[0].clone());
    assert!(!a.Equals(&d), "different statement counts");
}

#[test]
fn drop_duplicate_statements_keeps_the_first() {
    let mut p = policy(READ_B);
    p.Statements.push(p.Statements[0].clone());
    p.Statements.push(policy(WRITE_B).Statements[0].clone());
    p.Statements.push(p.Statements[1].clone());
    p.dropDuplicateStatements();
    assert_eq!(p.Statements.len(), 2);
    let mut q = policy(READ_B);
    q.Statements.push(q.Statements[0].clone());
    q.DropDuplicateStatements();
    assert_eq!(q.Statements.len(), 1);
}

#[test]
fn merging_policies() {
    let read = policy(READ_B);
    let write = policy(WRITE_B);
    let merged = read.Merge(&write);
    assert_eq!(merged.Statements.len(), 2);
    assert_eq!(merged.Version, DefaultVersion);
    assert!(merged.IsAllowed(&args(GetObjectAction, "b", "o")) && merged.IsAllowed(&args(PutObjectAction, "b", "o")));
    assert_eq!(read.Merge(&read).Statements.len(), 1, "duplicates are dropped");
    // inputs of every accepted shape
    assert_eq!(MergePolicies(Vec::<Policy>::new()), Policy::default());
    assert_eq!(MergePolicies([read.clone()]), read);
    assert_eq!(MergePolicies(vec![read.clone(), write.clone()]).Statements.len(), 2);
    let slice: &[Policy] = &[read.clone(), write.clone(), read.clone()];
    assert_eq!(MergePolicies(slice).Statements.len(), 2);
    // the version of the first policy that has one wins
    let mut no_version = read.clone();
    no_version.Version = String::new();
    let m = MergePolicies([no_version, write]);
    assert_eq!(m.Version, DefaultVersion);
}

#[test]
fn claims_lookup_over_the_three_map_types() {
    let mut hm: HashMap<String, serde_json::Value> = HashMap::new();
    hm.insert("policy".into(), json!("a, b ,,c"));
    let (set, ok) = GetValuesFromClaims(&hm, "policy");
    assert!(ok);
    assert_eq!(set.ToSlice(), vec!["a", "b", "c"]);

    let mut bm: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    bm.insert("policy".into(), json!(["x,y", 5, "z", null]));
    let (set, ok) = GetPoliciesFromClaims(&bm, "policy");
    assert!(ok);
    assert_eq!(set.ToSlice(), vec!["x", "y", "z"], "non-string array members are skipped");

    let mut jm = serde_json::Map::new();
    jm.insert("policy".into(), json!("only"));
    jm.insert("number".into(), json!(7));
    assert_eq!(GetValuesFromClaims(&jm, "policy").0.ToSlice(), vec!["only"]);
    let (set, ok) = GetValuesFromClaims(&jm, "number");
    assert!(!ok && set.IsEmpty(), "a number is not a policy list");
    let (set, ok) = GetValuesFromClaims(&jm, "missing");
    assert!(!ok && set.IsEmpty());
    // an empty string is a present claim with no values
    jm.insert("empty".into(), json!(" , "));
    let (set, ok) = GetValuesFromClaims(&jm, "empty");
    assert!(ok && set.IsEmpty());
}

#[test]
fn args_expose_policies_and_the_role_arn_from_claims() {
    let mut a = args(GetObjectAction, "b", "o");
    a.Claims.insert(PolicyName.to_string(), json!("readonly,writeonly"));
    a.Claims.insert("roleArn".to_string(), json!("arn:aws:iam::1:role/r"));
    let (policies, ok) = a.GetPolicies(PolicyName);
    assert!(ok);
    assert_eq!(policies.ToSlice(), vec!["readonly", "writeonly"]);
    assert_eq!(a.GetRoleArn(), "arn:aws:iam::1:role/r");
    assert_eq!(args(GetObjectAction, "b", "o").GetRoleArn(), "");
    a.Claims.insert("roleArn".to_string(), json!(12));
    assert_eq!(a.GetRoleArn(), "", "a non-string role ARN is ignored");
    assert_eq!(SessionPolicyName, "sessionPolicy");
}

#[test]
fn args_serialise_with_the_go_field_names() {
    let mut a = args_cv(GetObjectAction, "b", "o", cv(&[("username", &["al"])]));
    a.AccountName = "acct".into();
    a.Groups = vec!["g1".into()];
    a.OriginalAction = PutObjectAction;
    a.IsOwner = true;
    a.DenyOnly = true;
    a.Claims.insert("k".into(), json!("v"));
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
    let granted = read.IsAllowedActions("b", "o", &cv(&[]));
    assert!(granted.Contains(GetObjectAction));
    assert!(!granted.Contains(PutObjectAction));
    assert!(!granted.Contains(Action("admin:Heal")));
    // admin and KMS actions are reported through the same Action type
    let canned = DefaultPolicies.iter().find(|p| p.Name == "consoleAdmin").expect("canned consoleAdmin");
    let granted = canned.Definition.IsAllowedActions("", "", &cv(&[]));
    assert!(granted.Contains(Action("admin:Heal")));
    assert!(granted.Contains(Action("kms:CreateKey")));
    // self-service admin actions are implicitly granted to deny-only evaluation
    let deny_only = policy(DENY_SECRET).IsAllowedActions("b", "o", &cv(&[]));
    assert!(deny_only.Contains(Action("admin:CreateServiceAccount")));
    assert!(deny_only.Contains(Action("admin:ChangeMyPassword")));
    assert!(!deny_only.Contains(Action("admin:Heal")));
}

#[test]
fn canned_policies_are_valid_and_behave() {
    let names: Vec<&str> = DefaultPolicies.iter().map(|p| p.Name.as_str()).collect();
    for expected in ["readwrite", "readonly", "writeonly", "diagnostics", "consoleAdmin", "tablesAdmin", "iamAdmin", "infraAdmin"] {
        assert!(names.contains(&expected), "missing canned policy {expected}: {names:?}");
    }
    for p in DefaultPolicies.iter() {
        assert!(p.Definition.Validate().is_ok(), "{} must validate: {:?}", p.Name, p.Definition.Validate());
        assert_eq!(p.Definition.Version, DefaultVersion);
    }
    let get = |n: &str| DefaultPolicies.iter().find(|p| p.Name == n).unwrap().Definition.clone();
    let readonly = get("readonly");
    assert!(readonly.IsAllowed(&args(GetObjectAction, "any", "o")));
    assert!(!readonly.IsAllowed(&args(PutObjectAction, "any", "o")));
    let writeonly = get("writeonly");
    assert!(writeonly.IsAllowed(&args(PutObjectAction, "any", "o")));
    assert!(!writeonly.IsAllowed(&args(GetObjectAction, "any", "o")));
    let readwrite = get("readwrite");
    assert!(readwrite.IsAllowed(&args(DeleteObjectAction, "any", "o")));
    let console_readonly = get("consolereadonly");
    assert!(console_readonly.IsAllowed(&args(ListBucketAction, "any", "")));
}

#[test]
fn parse_config_accepts_and_validates() {
    let p = ParseConfig(READ_B.as_bytes()).unwrap();
    assert_eq!(p.Statements.len(), 1);
    assert_eq!(p.Version, DefaultVersion);
    // duplicates collapse and the ID survives
    let dup = r#"{"ID":"pid","Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::b/*"},
        {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    let p = policy(dup);
    assert_eq!(p.ID, "pid");
    assert_eq!(p.Statements.len(), 1);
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
            Err(std::io::Error::new(std::io::ErrorKind::Other, "disk gone"))
        }
    }
    assert_eq!(ParseConfig(Broken).unwrap_err().to_string(), "disk gone");
    assert_eq!(ParseConfigStrict(Broken).unwrap_err().to_string(), "disk gone");
    assert_eq!(ParseBucketPolicyConfig(Broken, "b").unwrap_err().to_string(), "disk gone");
}

#[test]
fn parse_config_strict_is_stricter() {
    let ok = ParseConfigStrict(READ_B.as_bytes()).unwrap();
    assert_eq!(ok.Statements.len(), 1);
    assert!(ParseConfigStrict(format!("\n\t{READ_B}\r\n").as_bytes()).is_ok(), "surrounding space is trimmed");
    for bad in ["", "   ", "[]", "\"x\"", "null", "{} {}", r#"{"Statement":[]} trailing"#, "{"] {
        assert_eq!(
            ParseConfigStrict(bad.as_bytes()).unwrap_err().to_string(),
            "policy document must be a JSON object",
            "input {bad:?}"
        );
    }
    let unknown = r#"{"Version":"2012-10-17","Foo":1,"Statement":[
        {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    assert!(ParseConfig(unknown.as_bytes()).is_ok(), "the lenient parser ignores unknown fields");
    assert_eq!(ParseConfigStrict(unknown.as_bytes()).unwrap_err().to_string(), "json: unknown field \"Foo\"");
    let bare = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::"]}]}"#;
    assert!(ParseConfig(bare.as_bytes()).is_ok());
    assert!(ParseConfigStrict(bare.as_bytes()).unwrap_err().to_string().contains("an ARN prefix with no resource"));
    let dup = r#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]},
        {"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}]}"#;
    assert_eq!(ParseConfigStrict(dup.as_bytes()).unwrap().Statements.len(), 1);
    let bad_type = r#"{"Version":1,"Statement":[]}"#;
    assert!(ParseConfigStrict(bad_type.as_bytes()).unwrap_err().to_string().contains("cannot unmarshal number"));
}
