use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashMap;
use crate::authorize_policies::user_policy::{document, parse, reason, statement, user_with};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_policies_of_the_groups_of_a_user_take_part_through_the_arguments() {
    let server = TestServer::start("authz-direct-args") .await;
    let user = user_with(&server, "alice", vec![statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::*"], None)]).await;
    let args = policy::Args { account_name: "alice".into(), action: policy::GET_OBJECT_ACTION, bucket_name: "bucket".into(), object_name: "key".into(), ..Default::default() };
    user.authorize_args(args.clone(), None).await.unwrap();
    let refused = policy::Args { action: policy::DELETE_BUCKET_ACTION, ..args };
    let error = user.authorize_args(refused, None).await.failure();
    assert!(reason(error).starts_with("the batch job submitter is not allowed"));
}

#[test]
fn a_statement_needs_the_request_only_when_it_may_apply_and_depends_on_what_the_job_lacks() {
    let args = policy::Args { action: policy::GET_OBJECT_ACTION, bucket_name: "bucket".into(), object_name: "key".into(), ..Default::default() };
    let supplied: HashMap<String, bool> = HashMap::new();
    let first = |value: serde_json::Value| parse(&document(vec![value])).statements[0].clone();

    // the action does not match: nothing to decide
    let other_action = first(statement("Allow", &["s3:PutObject"], &["arn:aws:s3:::bucket/*"], Some(serde_json::json!({"IpAddress": {"aws:SourceIp": "10.0.0.0/8"}}))));
    assert!(!batch_statement_needs_request(&other_action, &args, &supplied));
    // the resources rule the key out
    let other_resource = first(statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::elsewhere/*"], Some(serde_json::json!({"IpAddress": {"aws:SourceIp": "10.0.0.0/8"}}))));
    assert!(!batch_statement_needs_request(&other_resource, &args, &supplied));
    // no condition at all
    let plain = first(statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], None));
    assert!(!batch_statement_needs_request(&plain, &args, &supplied));
    // a condition key that is not supplied
    let guarded = first(statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], Some(serde_json::json!({"IpAddress": {"aws:SourceIp": "10.0.0.0/8"}}))));
    assert!(batch_statement_needs_request(&guarded, &args, &supplied));
    // the same key once the job supplies it
    let mut with_username: HashMap<String, bool> = HashMap::new();
    with_username.insert("aws:username".into(), true);
    let by_user = first(statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], Some(serde_json::json!({"StringEquals": {"aws:username": "alice"}}))));
    assert!(!batch_statement_needs_request(&by_user, &args, &with_username));
    assert!(batch_statement_needs_request(&by_user, &args, &supplied));
    // a variable in a condition value
    let variable_value = first(statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], Some(serde_json::json!({"StringEquals": {"aws:username": "${aws:SourceIp}"}}))));
    assert!(batch_statement_needs_request(&variable_value, &args, &with_username));
    // a variable in a resource
    let variable_resource = first(statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/${aws:SourceIp}/*"], None));
    assert!(batch_statement_needs_request(&variable_resource, &args, &supplied));
    // not actions
    let not_actions = first(serde_json::json!({"Effect": "Allow", "NotAction": ["s3:GetObject"], "Resource": ["arn:aws:s3:::bucket/*"], "Condition": {"IpAddress": {"aws:SourceIp": "10.0.0.0/8"}}}));
    assert!(!batch_statement_needs_request(&not_actions, &args, &supplied));
}

#[test]
fn the_resources_of_a_statement_are_matched_for_an_object_and_for_a_bucket_request() {
    let first = |value: serde_json::Value| parse(&document(vec![value])).statements[0].clone();
    let object_request = policy::Args { action: policy::GET_OBJECT_ACTION, bucket_name: "bucket".into(), object_name: "/dir/key".into(), ..Default::default() };
    let bucket_request = policy::Args { action: policy::LIST_BUCKET_ACTION, bucket_name: "bucket".into(), ..Default::default() };
    let for_objects = first(statement("Allow", &["s3:GetObject", "s3:ListBucket"], &["arn:aws:s3:::bucket/dir/*"], None));
    assert!(batch_statement_may_apply(&for_objects, &object_request));
    assert!(!batch_statement_may_apply(&for_objects, &bucket_request));
    let for_bucket = first(statement("Allow", &["s3:ListBucket"], &["arn:aws:s3:::bucket"], None));
    assert!(batch_statement_may_apply(&for_bucket, &bucket_request));
    let excluded = first(serde_json::json!({"Effect": "Allow", "Action": ["s3:GetObject"], "NotResource": ["arn:aws:s3:::bucket/dir/*"]}));
    assert!(!batch_statement_may_apply(&excluded, &object_request));
    let anything = first(serde_json::json!({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::*"]}));
    assert!(batch_statement_may_apply(&anything, &object_request));
    // the actions of S3 Tables and vectors are translated by the evaluator
    let tables = first(serde_json::json!({"Effect": "Allow", "Action": ["s3tables:GetTable"], "Resource": ["arn:aws:s3tables:::bucket/x"]}));
    assert!(batch_statement_may_apply(&tables, &object_request));
    // a resource of another kind than S3
    let other_kind = first(serde_json::json!({"Effect": "Allow", "Action": ["kms:KeyStatus"], "Resource": ["arn:minio:kms:::key-1"]}));
    assert!(batch_statement_may_apply(&other_kind, &object_request));
}

/// The condition keys of a job that supplies the user name only.
fn username_supplied() -> HashMap<String, bool> {
    let mut supplied: HashMap<String, bool> = HashMap::new();
    supplied.insert("aws:username".into(), true);
    supplied
}

#[test]
fn the_variables_a_job_does_not_supply_are_found_in_resources() {
    let supplied = username_supplied();
    assert!(!batch_unsupplied_variable("bucket/${aws:username}/x", &supplied));
    assert!(batch_unsupplied_variable("bucket/${aws:SourceIp}/x", &supplied));
    assert!(!batch_unsupplied_variable("bucket/${not-a-key}/x", &supplied), "only the keys the evaluator expands count");
    assert!(!batch_unsupplied_variable("bucket/${unterminated", &supplied));
    assert!(!batch_unsupplied_variable("bucket/plain", &supplied));
}

#[test]
fn the_variables_a_job_does_not_supply_are_found_in_condition_values() {
    let supplied = username_supplied();
    let unsupplied = br#"{"StringEquals": {"aws:username": "${aws:SourceIp}"}}"#;
    assert!(batch_conditions_need_variables(unsupplied, &supplied));
    let supplied_value = br#"{"StringEquals": {"s3:prefix": "${aws:username}/"}}"#;
    assert!(!batch_conditions_need_variables(supplied_value, &supplied));
    assert!(batch_conditions_need_variables(b"not json", &supplied));
    assert!(!batch_conditions_need_variables(br#"{"Bool": {"aws:SecureTransport": "${aws:SourceIp}"}}"#, &supplied), "only string comparisons substitute variables");
    assert!(batch_conditions_need_variables(br#"{"ForAnyValue:StringLikeIfExists": {"s3:prefix": "${aws:SourceIp}"}}"#, &supplied));
    assert!(!batch_conditions_need_variables(br#"{"StringEquals": {"s3:prefix": ["plain", "other"]}}"#, &supplied));
}

#[test]
fn the_binary_values_of_a_condition_are_decoded_before_the_variables_are_looked_for() {
    let supplied = username_supplied();
    assert!(!batch_conditions_need_variables(br#"{"BinaryEquals": {"s3:prefix": "cGxhaW4="}}"#, &supplied));
    assert!(batch_conditions_need_variables(br#"{"BinaryEquals": {"s3:prefix": "***"}}"#, &supplied), "a value that does not decode cannot be shown to be free of variables");
}

#[test]
fn the_keys_of_a_condition_are_supplied_by_the_job_by_name_or_by_claim() {
    let mut supplied: HashMap<String, bool> = HashMap::new();
    supplied.insert("username".into(), true);
    assert!(batch_key_supplied(&supplied, "username"));
    assert!(batch_key_supplied(&supplied, "username/extra"));
    assert!(!batch_key_supplied(&supplied, "SourceIp"));
    assert!(batch_key_supplied(&supplied, "jwt:sub"));
    assert!(batch_key_supplied(&supplied, "ldap:user"));

    let mut asked = request(policy::GET_OBJECT_ACTION, "bucket", "key");
    let keys = asked.supplied_condition_keys();
    assert_eq!(keys.len(), BATCH_SERVER_CONDITION_KEYS.len());
    asked.tags_unknown = true;
    let without_tags = asked.supplied_condition_keys();
    assert_eq!(without_tags.len(), keys.len() - 1, "the tags of the version are no longer known");
    asked.values.insert("prefix".into(), vec!["a/".into()]);
    asked.values.insert("RequestObjectTag/team".into(), vec!["blue".into()]);
    asked.values.insert("unknown-key".into(), vec!["x".into()]);
    let with_values = asked.supplied_condition_keys();
    assert_eq!(with_values.len(), without_tags.len() + 2);
    assert!(!with_values.contains_key("unknown-key"));
}

#[test]
fn a_policy_is_kept_as_it_is_unless_an_allow_needs_the_request() {
    let args = policy::Args { action: policy::GET_OBJECT_ACTION, bucket_name: "bucket".into(), object_name: "key".into(), ..Default::default() };
    let supplied: HashMap<String, bool> = HashMap::new();
    assert!(matches!(batch_context_free(None, &args, &supplied), (None, false, false)));

    let guarded = serde_json::json!({"IpAddress": {"aws:SourceIp": "10.0.0.0/8"}});
    let plain = parse(&document(vec![statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], None)]));
    let (kept, dropped, refuses) = batch_context_free(Some(plain.clone()), &args, &supplied);
    assert_eq!((kept.unwrap().statements.len(), dropped, refuses), (1, false, false));

    let mixed = parse(&document(vec![
        statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], None),
        statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], Some(guarded.clone())),
        statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/other/*"], None),
    ]));
    let (kept, dropped, refuses) = batch_context_free(Some(mixed), &args, &supplied);
    assert_eq!((kept.unwrap().statements.len(), dropped, refuses), (2, true, false));

    let denying = parse(&document(vec![statement("Deny", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], Some(guarded))]));
    let (kept, dropped, refuses) = batch_context_free(Some(denying), &args, &supplied);
    assert!(kept.is_some());
    assert_eq!((dropped, refuses), (false, true));
}

/// Maps the start requests of a job to (action, bucket, prefix) triples.
fn list_of(requests: &[BatchAuthzRequest]) -> Vec<(policy::Action, String, String)> {
    requests.iter().map(|asked| (asked.action, asked.bucket.clone(), asked.values["prefix"][0].clone())).collect()
}

fn expiring_job() -> BatchJobRequest {
    BatchJobRequest { expire: Some(BatchJobExpire { bucket: "expiring".into(), prefix: BatchJobPrefix(vec!["b/".into(), "a/".into(), "a/x".into()]), ..Default::default() }), ..Default::default() }
}

fn rotating_job() -> BatchJobRequest {
    BatchJobRequest { key_rotate: Some(BatchJobKeyRotateV1 { bucket: "rotating".into(), prefix: "p/".into(), ..Default::default() }), ..Default::default() }
}

#[test]
fn the_requests_an_expire_or_rotate_job_starts_with_are_the_listings_of_its_walk() {
    let expire = expiring_job();
    assert_eq!(
        list_of(&expire.start_authz_requests()),
        vec![
            (policy::LIST_BUCKET_ACTION, "expiring".to_string(), "a/".to_string()),
            (policy::LIST_BUCKET_VERSIONS_ACTION, "expiring".to_string(), "a/".to_string()),
            (policy::LIST_BUCKET_ACTION, "expiring".to_string(), "b/".to_string()),
            (policy::LIST_BUCKET_VERSIONS_ACTION, "expiring".to_string(), "b/".to_string()),
        ]
    );
    let everything = BatchJobRequest { expire: Some(BatchJobExpire { bucket: "all".into(), ..Default::default() }), ..Default::default() };
    assert_eq!(list_of(&everything.start_authz_requests())[0].2, "");

    let rotate = rotating_job();
    assert_eq!(list_of(&rotate.start_authz_requests())[0], (policy::LIST_BUCKET_ACTION, "rotating".to_string(), "p/".to_string()));
}

#[test]
fn the_requests_a_replicate_job_starts_with_are_the_listings_of_its_source() {
    let replicate_out = BatchJobRequest {
        replicate: Some(BatchJobReplicateV1 { source: BatchJobReplicateSource { bucket: "local".into(), prefix: BatchJobPrefix(vec!["x/".into()]), ..Default::default() }, ..Default::default() }),
        ..Default::default()
    };
    assert_eq!(list_of(&replicate_out.start_authz_requests())[0], (policy::LIST_BUCKET_ACTION, "local".to_string(), "x/".to_string()));
    let replicate_in = BatchJobRequest {
        replicate: Some(BatchJobReplicateV1 { source: BatchJobReplicateSource { creds: BatchJobReplicateCredentials { access_key: "a".into(), ..Default::default() }, ..Default::default() }, ..Default::default() }),
        ..Default::default()
    };
    assert!(replicate_in.start_authz_requests().is_empty(), "a pull lists a remote bucket: nothing of this cluster to authorize up front");
    assert!(BatchJobRequest::default().start_authz_requests().is_empty());
}

#[test]
fn a_job_counts_its_sections() {
    let expire = expiring_job();
    let rotate = rotating_job();
    assert_eq!(BatchJobRequest::default().job_sections(), 0);
    assert_eq!(expire.job_sections(), 1);
    assert_eq!(BatchJobRequest { expire: expire.expire.clone(), key_rotate: rotate.key_rotate.clone(), ..Default::default() }.job_sections(), 2);
    assert!(ERR_BATCH_JOB_SECTIONS.reason.contains("exactly one job type"));
}
