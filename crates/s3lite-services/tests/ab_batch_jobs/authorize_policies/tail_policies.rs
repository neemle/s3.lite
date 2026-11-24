//! The corners of the policy evaluation of a job: statements that all need the request, conditions of other kinds than text,
//! object tags that are no tags.
use crate::authorize_policies::user_policy::{document, parse, statement, user_with};
use crate::common::*;
use crate::prelude::*;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashMap;

#[test]
fn a_policy_whose_allows_all_need_the_request_keeps_only_the_statements_that_do_not() {
    let args = policy::Args { action: policy::GET_OBJECT_ACTION, bucket_name: "bucket".into(), object_name: "key".into(), ..Default::default() };
    let supplied: HashMap<String, bool> = HashMap::new();
    let guarded = serde_json::json!({"IpAddress": {"aws:SourceIp": "10.0.0.0/8"}});
    let policy = parse(&document(vec![
        statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], Some(guarded.clone())),
        statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/*"], None),
        // (a statement the same as another is kept once)
        statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::bucket/key"], Some(guarded)),
    ]));
    let (kept, dropped, refuses) = batch_context_free(Some(policy), &args, &supplied);
    assert_eq!((kept.unwrap().statements.len(), dropped, refuses), (1, true, false));
}

#[test]
fn a_condition_value_that_is_no_text_is_taken_for_one_that_may_hold_variables() {
    let supplied: HashMap<String, bool> = HashMap::new();
    assert!(batch_conditions_need_variables(br#"{"StringEquals": {"s3:prefix": 5}}"#, &supplied));
    assert!(batch_conditions_need_variables(br#"{"StringEquals": {"s3:prefix": true}}"#, &supplied));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tags_that_are_no_tags_give_no_condition_values() {
    let server = TestServer::start("tail-tags").await;
    let user = user_with(&server, "alice", vec![statement("Allow", &["s3:GetObject"], &["arn:aws:s3:::*"], None)]).await;
    let mut asked = request(policy::GET_OBJECT_ACTION, "bucket", "key");
    asked.tags = (0..11).map(|index| format!("k{index}=v")).collect::<Vec<_>>().join("&");
    let values = user.condition_values(&asked);
    assert!(!values.keys().any(|name| name.starts_with("ExistingObjectTag/")));
}
