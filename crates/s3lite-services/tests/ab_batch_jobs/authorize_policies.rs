//! What a batch job may do: its submitter's policies are evaluated without a request, so a statement that needs request
//! context is dropped (an Allow) or refuses the action (a Deny), and a session policy limits what the mapped policies allow.
use anyhow::Error;
use crate::common::{
    Failure, auth_of, job_user, request, root_credentials, service_account, submitter_of,
    temporary_credentials,
};
use s3lite_batch::batch_authz::{
    BATCH_AUTHZ_MARKER, BATCH_SERVER_CONDITION_KEYS, BatchAuthzRequest, BatchJobSubmitterPtr,
    ERR_BATCH_JOB_SECTIONS, batch_conditions_need_variables, batch_context_free,
    batch_denied_reason, batch_key_supplied, batch_statement_may_apply,
    batch_statement_needs_request, batch_unsupplied_variable, is_batch_job_authz_error,
};
use s3lite_batch::batch_expire::BatchJobExpire;
use s3lite_batch::batch_handlers::{BatchJobPrefix, BatchJobRequest};
use s3lite_batch::batch_principal::BatchJobPrincipal;
use s3lite_batch::batch_replicate::{BatchJobReplicateCredentials, BatchJobReplicateSource, BatchJobReplicateV1};
use s3lite_batch::batch_rotate::BatchJobKeyRotateV1;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{condition, service};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashMap;

fn parse(document: &serde_json::Value) -> policy::Policy {
    policy::parse_config(document.to_string().as_bytes()).expect("policy")
}

fn statement(effect: &str, actions: &[&str], resources: &[&str], condition: Option<serde_json::Value>) -> serde_json::Value {
    let mut value = serde_json::json!({"Effect": effect, "Action": actions, "Resource": resources});
    if let Some(condition) = condition {
        value["Condition"] = condition;
    }
    value
}

fn document(statements: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({"Version": "2012-10-17", "Statement": statements})
}

async fn user_with(server: &TestServer, access_key: &str, statements: Vec<serde_json::Value>) -> BatchJobPrincipal {
    let credentials = server.add_user(access_key, &format!("{access_key}-secret-key"), Some(&document(statements).to_string())).await;
    Some(submitter_of(server, &credentials)).principal(auth_of(server), &Ctx::background()).await.expect("principal")
}

fn get(bucket: &str, object: &str) -> BatchAuthzRequest {
    request(policy::GET_OBJECT_ACTION, bucket, object)
}

fn reason(error: Error) -> String {
    assert!(is_batch_job_authz_error(&error), "not a refusal: {error}");
    error.to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_may_do_anything_and_a_user_what_its_mapped_policies_allow() {
    let server = TestServer::start("authz-basic").await;
    let owner = Some(submitter_of(&server, &root_credentials())).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    owner.authorize(request(policy::DELETE_BUCKET_ACTION, "bucket", "")).await.unwrap();

    let user = user_with(&server, "alice", vec![statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], None)]).await;
    user.authorize(get("bucket", "key")).await.unwrap();
    let refused = user.authorize(request(policy::PUT_OBJECT_ACTION, "bucket", "key")).await.failure();
    assert_eq!(reason(refused), "the batch job submitter is not allowed s3:PutObject on bucket/key");
    let refused = user.authorize(get("other", "key")).await.failure();
    assert!(reason(refused).ends_with("on other/key"));
    let mut versioned = request(policy::DELETE_OBJECT_VERSION_ACTION, "bucket", "key");
    versioned.version_id = "v1".into();
    assert!(reason(user.authorize(versioned).await.failure()).ends_with("on bucket/key (versionId v1)"));
    assert_eq!(batch_denied_reason(&request(policy::LIST_BUCKET_ACTION, "bucket", "")), "the batch job submitter is not allowed s3:ListBucket on bucket");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_without_a_policy_may_do_nothing() {
    let server = TestServer::start("authz-nothing").await;
    let credentials = server.add_user("empty", "empty-secret-key", None).await;
    let principal = Some(submitter_of(&server, &credentials)).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    assert!(reason(principal.authorize(get("bucket", "key")).await.failure()).contains("is not allowed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_allow_that_needs_request_context_grants_nothing_to_a_job() {
    let server = TestServer::start("authz-context-allow").await;
    let from_network = serde_json::json!({"IpAddress": {"aws:SourceIp": "10.0.0.0/8"}});
    let user = user_with(
        &server,
        "alice",
        vec![
            statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::guarded/*"], Some(from_network)),
            statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::open/*"], None),
        ],
    )
    .await;
    assert!(reason(user.authorize(get("guarded", "key")).await.failure()).contains("is not allowed"));
    user.authorize(get("open", "key")).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deny_that_needs_request_context_refuses_the_action_instead_of_being_skipped() {
    let server = TestServer::start("authz-context-deny").await;
    let from_network = serde_json::json!({"IpAddress": {"aws:SourceIp": "10.0.0.0/8"}});
    let user = user_with(
        &server,
        "alice",
        vec![statement("Allow", &["s3:*"], &["arn:aws:s3:::*"], None), statement("Deny", &["s3:GetObject"], &["arn:aws:s3:::guarded/*"], Some(from_network))],
    )
    .await;
    let refused = user.authorize(get("guarded", "key")).await.failure();
    assert!(reason(refused).contains("depends on request context"));
    user.authorize(get("elsewhere", "key")).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conditions_on_what_the_job_supplies_are_evaluated() {
    let server = TestServer::start("authz-supplied").await;
    let by_prefix = serde_json::json!({"StringEquals": {"s3:prefix": "logs/"}});
    let by_tag = serde_json::json!({"StringEquals": {"s3:ExistingObjectTag/team": "blue"}});
    let user = user_with(
        &server,
        "alice",
        vec![
            statement("Allow", &["s3:ListBucket"], &["arn:aws:s3:::bucket"], Some(by_prefix)),
            statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], Some(by_tag)),
        ],
    )
    .await;

    let mut list = request(policy::LIST_BUCKET_ACTION, "bucket", "");
    list.values.insert("prefix".into(), vec!["logs/".into()]);
    user.authorize(list.clone()).await.unwrap();
    list.values.insert("prefix".into(), vec!["other/".into()]);
    assert!(user.authorize(list).await.is_err());
    // without a prefix value the job does not supply the key: the statement grants nothing
    assert!(user.authorize(request(policy::LIST_BUCKET_ACTION, "bucket", "")).await.is_err());

    let mut tagged = get("bucket", "key");
    tagged.tags = "team=blue&env=prod".into();
    user.authorize(tagged.clone()).await.unwrap();
    tagged.tags = "team=red".into();
    assert!(user.authorize(tagged.clone()).await.is_err());
    tagged.tags = "team=blue".into();
    tagged.tags_unknown = true;
    assert!(user.authorize(tagged).await.is_err(), "the tags of a version the job did not read are not context it has");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn variables_of_the_resource_and_of_the_conditions_decide_whether_a_statement_needs_context() {
    let server = TestServer::start("authz-variables").await;
    let user = user_with(
        &server,
        "alice",
        vec![
            statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::home/${aws:username}/*"], None),
            statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::byip/${aws:SourceIp}/*"], None),
            statement("Allow", &["s3:PutObject"], &["arn:aws:s3:::bucket/*"], Some(serde_json::json!({"StringEquals": {"aws:userid": "${aws:SourceIp}"}}))),
        ],
    )
    .await;
    user.authorize(get("home", "alice/file")).await.unwrap();
    assert!(user.authorize(get("home", "bob/file")).await.is_err());
    assert!(user.authorize(get("byip", "10.0.0.1/file")).await.is_err(), "the source address is not known to a job");
    assert!(user.authorize(request(policy::PUT_OBJECT_ACTION, "bucket", "key")).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_policy_limits_a_service_account_to_what_the_policy_of_the_parent_also_allows() {
    let server = TestServer::start("authz-service-session").await;
    job_user(&server, "alice").await;
    let session = parse(&document(vec![statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::*"], None)]));
    let limited = service_account(&server, "alice", Some(session)).await;
    let inherited = service_account(&server, "alice", None).await;

    let limited = Some(submitter_of(&server, &limited)).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    limited.authorize(get("bucket", "key")).await.unwrap();
    assert!(limited.authorize(request(policy::PUT_OBJECT_ACTION, "bucket", "key")).await.is_err());

    let inherited = Some(submitter_of(&server, &inherited)).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    inherited.authorize(get("bucket", "key")).await.unwrap();
    inherited.authorize(request(policy::PUT_OBJECT_ACTION, "bucket", "key")).await.unwrap();
    assert!(inherited.authorize(request(policy::DELETE_BUCKET_ACTION, "bucket", "")).await.is_err(), "the policy of the parent is the limit");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_account_of_the_root_user_needs_no_mapped_policy() {
    let server = TestServer::start("authz-service-root").await;
    let service = service_account(&server, "rootaccesskey", None).await;
    let principal = Some(submitter_of(&server, &service)).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    principal.authorize(request(policy::DELETE_BUCKET_ACTION, "bucket", "")).await.unwrap();

    let session = parse(&document(vec![statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::*"], None)]));
    let limited = service_account(&server, "rootaccesskey", Some(session)).await;
    let principal = Some(submitter_of(&server, &limited)).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    principal.authorize(get("bucket", "key")).await.unwrap();
    assert!(principal.authorize(request(policy::DELETE_BUCKET_ACTION, "bucket", "")).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_temporary_credential_follows_the_policy_of_its_parent_and_its_session_policy() {
    let server = TestServer::start("authz-temporary").await;
    let policy_document = document(vec![statement("Allow", &["s3:GetObject", "s3:PutObject"], &["arn:aws:s3:::*"], None)]).to_string();
    let parent = server.add_user("alice", "alice-secret-key", Some(&policy_document)).await;
    drop(parent);

    let plain = temporary_credentials(&server, "alice", "policy-of-alice", None).await;
    let plain = Some(submitter_of(&server, &plain)).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    plain.authorize(get("bucket", "key")).await.unwrap();
    assert!(plain.authorize(request(policy::DELETE_BUCKET_ACTION, "bucket", "")).await.is_err());

    let session = document(vec![statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::*"], None)]).to_string();
    let limited = temporary_credentials(&server, "alice", "policy-of-alice", Some(&session)).await;
    let limited = Some(submitter_of(&server, &limited)).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    limited.authorize(get("bucket", "key")).await.unwrap();
    assert!(limited.authorize(request(policy::PUT_OBJECT_ACTION, "bucket", "key")).await.is_err());

    let of_root = temporary_credentials(&server, "rootaccesskey", "", None).await;
    let of_root = Some(submitter_of(&server, &of_root)).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    of_root.authorize(request(policy::DELETE_BUCKET_ACTION, "bucket", "")).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_condition_values_of_a_job_are_the_ones_of_its_identity_and_of_the_object() {
    let server = TestServer::start("authz-values").await;
    let user = user_with(&server, "alice", vec![statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::*"], None)]).await;
    let mut asked = get("bucket", "key");
    asked.version_id = "v9".into();
    asked.tags = "team=blue&env=prod".into();
    asked.values.insert("prefix".into(), vec!["logs/".into()]);
    let values = user.condition_values(&asked);
    assert_eq!(values["username"], vec!["alice".to_string()]);
    assert_eq!(values["principaltype"], vec!["User".to_string()]);
    assert_eq!(values["authType"], vec![BATCH_AUTHZ_MARKER.to_string()]);
    assert_eq!(values["versionid"], vec!["v9".to_string()]);
    assert_eq!(values["ExistingObjectTag/team"], vec!["blue".to_string()]);
    assert_eq!(values["prefix"], vec!["logs/".to_string()]);
    assert!(values.contains_key("CurrentTime") && values.contains_key("EpochTime"));

    let owner = Some(submitter_of(&server, &root_credentials())).principal(auth_of(&server), &Ctx::background()).await.unwrap();
    assert_eq!(owner.condition_values(&get("bucket", "key"))["principaltype"], vec!["Account".to_string()]);
    assert!(!owner.condition_values(&get("bucket", "key")).contains_key("versionid"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn claims_and_groups_become_condition_values_but_never_replace_what_the_job_supplies() {
    let server = TestServer::start("authz-claims") .await;
    let user = user_with(&server, "alice", vec![statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::*"], None)]).await;
    let mut principal = user.clone();
    principal.claims.insert("ldapUsername".into(), serde_json::json!("ALICE"));
    principal.claims.insert("versionid".into(), serde_json::json!("claimed"));
    principal.claims.insert("x-amz-meta".into(), serde_json::json!("claimed"));
    principal.claims.insert("groups".into(), serde_json::json!(["g1", "g2", 7]));
    let values = principal.condition_values(&get("bucket", "key"));
    assert_eq!(values["groups"], vec!["g1".to_string(), "g2".to_string()]);
    assert_eq!(values["username"], vec!["ALICE".to_string()], "the short name of an LDAP session replaces the user name");
    assert!(!values.contains_key("versionid"), "no claim stands for the version of the object");
    assert!(!values.contains_key("x-amz-meta"));
    assert_eq!(values["principaltype"], vec!["AssumedRole".to_string()]);

    let mut grouped = user.clone();
    grouped.groups = vec!["staff".into()];
    assert_eq!(grouped.condition_values(&get("bucket", "key"))["groups"], vec!["staff".to_string()]);
    // a claim that is text and no list is a value like any other claim: the groups of the principal do not replace it
    grouped.claims.insert("groups".into(), serde_json::json!("not-a-list"));
    assert_eq!(grouped.condition_values(&get("bucket", "key"))["groups"], vec!["not-a-list".to_string()]);
}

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
