use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashMap;

pub(super) fn parse(document: &serde_json::Value) -> policy::Policy {
    policy::parse_config(document.to_string().as_bytes()).expect("policy")
}

pub(super) fn statement(effect: &str, actions: &[&str], resources: &[&str], condition: Option<serde_json::Value>) -> serde_json::Value {
    let mut value = serde_json::json!({"Effect": effect, "Action": actions, "Resource": resources});
    if let Some(condition) = condition {
        value["Condition"] = condition;
    }
    value
}

pub(super) fn document(statements: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({"Version": "2012-10-17", "Statement": statements})
}

pub(super) async fn user_with(server: &TestServer, access_key: &str, statements: Vec<serde_json::Value>) -> BatchJobPrincipal {
    let credentials = server.add_user(access_key, &format!("{access_key}-secret-key"), Some(&document(statements).to_string())).await;
    Some(submitter_of(server, &credentials)).principal(auth_of(server), &Ctx::background()).await.expect("principal")
}

fn get(bucket: &str, object: &str) -> BatchAuthzRequest {
    request(policy::GET_OBJECT_ACTION, bucket, object)
}

pub(super) fn reason(error: Error) -> String {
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
