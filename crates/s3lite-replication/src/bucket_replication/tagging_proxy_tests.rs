//! The tagging of a version this node does not have: which replicas may be asked for it, what their answer means,
//! and what the authorization of the caller does to the answer.
use super::*;
use crate::*;
use crate::bucket_replication::bucket_config_doubles_tests::{BucketConfigs, with_bucket_configs};
use crate::bucket_replication::object_doubles_tests::with_replication_state;
use crate::bucket_replication::target_workflow_tests::{ARN, OBJECT, TARGET_PATH, VERSION, planned, planned_at, remote, reply};
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::pkg::policy;
use crate::prelude::*;
use crate::s3_client::pkg::tags;
use crate::{AppState, AuthCtx, BucketPolicyQueries, ObjectOptions, PolicySysHandle, ReqHead};
use http::{HeaderMap, Method, StatusCode, Uri};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use std::sync::Arc;

const SOURCE: &str = "source-bucket";
const OTHER: &str = "arn:other-replica";
const TAGS_XML: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>audit</Value></Tag></TagSet></Tagging>";

/// The caller may read and write the tags of the object of SOURCE.
const ALLOW_TAGGING: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObjectTagging","s3:GetObjectVersionTagging","s3:PutObjectTagging","s3:DeleteObjectTagging"],"Resource":"arn:aws:s3:::source-bucket/*"}]}"#;

/// The caller may read the object but never its tags.
const ALLOW_OBJECT_ONLY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::source-bucket/*"}]}"#;

/// The tags are granted, except on a version that carries team=audit.
const DENY_AUDIT_TAGS: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObjectTagging","Resource":"arn:aws:s3:::source-bucket/*"},{"Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObjectTagging","Resource":"arn:aws:s3:::source-bucket/*","Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}}]}"#;

/// The bucket policy the caller is authorized with; nothing else about the bucket is asked for.
struct ReportsPolicy(Arc<policy::BucketPolicy>);

s3lite_service_core::impl_hub_any!(ReportsPolicy);

#[async_trait::async_trait]
impl BucketPolicyQueries for ReportsPolicy {
    async fn get_value(&self, bucket: &str) -> Result<Arc<policy::BucketPolicy>> {
        anyhow::ensure!(bucket == SOURCE, "no policy for {bucket}");
        Ok(self.0.clone())
    }
    async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool {
        args.bucket_name == SOURCE && self.0.is_allowed(&args)
    }
}

/// The node of a test: the policy of the caller and the registry of the replicas it can reach.
fn node(document: &[u8]) -> (&'static AppState, Arc<crate::bucket_targets::BucketTargetSys>) {
    let app = Box::leak(Box::new(AppState::new()));
    with_bucket_configs(app, BucketConfigs::default());
    let parsed = policy::parse_bucket_policy_config(document, SOURCE).expect("the policy of the test parses");
    app.buckets.policy_sys.svc_set(Some(Arc::new(ReportsPolicy(Arc::new(parsed))) as Arc<dyn PolicySysHandle>));
    (app, with_replication_state(app))
}

/// The caller of the tagging request: an anonymous principal working on SOURCE/OBJECT.
fn caller(app: &'static AppState) -> (Ctx, ReqHead, AuthCtx<'static>) {
    let ctx = set_req_info(&Ctx::background(), ReqInfo::default());
    let info = request_info(&ctx);
    info.set_bucket_name(SOURCE.to_string());
    info.set_object_name(OBJECT.to_string());
    let head = ReqHead::new(&Method::GET, &format!("/{SOURCE}/{OBJECT}?tagging").parse::<Uri>().unwrap(), &HeaderMap::new(), "192.0.2.10:41000", true);
    (ctx, head, AuthCtx::of(app))
}

/// The replicas configured on the bucket of the request.
fn bucket_targets(arns: &[&str]) -> admin_types::BucketTargets {
    admin_types::BucketTargets {
        targets: arns.iter().map(|arn| admin_types::BucketTarget { arn: (*arn).into(), endpoint: "replica.example.test".into(), target_bucket: "replica-bucket".into(), ..Default::default() }).collect(),
        ..Default::default()
    }
}

fn registered(registry: &crate::bucket_targets::BucketTargetSys, arn: &str, client: TargetClient) {
    registry.arn_remotes_map.lock().insert(arn.to_string(), ArnTarget { client: Some(Arc::new(client)), ..Default::default() });
}

fn tags_reply() -> http::Response<ReqBody> {
    reply(StatusCode::OK, &[], TAGS_XML)
}

fn missing_reply() -> http::Response<ReqBody> {
    reply(StatusCode::NOT_FOUND, &[("x-s3lite-error-code", "NoSuchVersion")], "")
}

fn refused_reply() -> http::Response<ReqBody> {
    reply(StatusCode::FORBIDDEN, &[("x-s3lite-error-code", "AccessDenied")], "")
}

fn written_reply() -> http::Response<ReqBody> {
    reply(StatusCode::NO_CONTENT, &[], "")
}

fn options(version_id: &str) -> ObjectOptions {
    ObjectOptions { version_id: version_id.into(), ..Default::default() }
}

fn new_tags() -> tags::Tags {
    tags::parse_object_xml(TAGS_XML.as_bytes()).expect("the tags of the test are a valid tagging document")
}
#[tokio::test]
async fn the_tags_of_a_replica_answer_the_tagging_read_of_a_version_this_node_does_not_have() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (target, wire) = remote(vec![tags_reply()]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE, "the caller may read the tags of this object");
    assert!(result.err.is_none(), "nothing failed");
    assert_eq!(found.expect("the replica answered").string(), "team=audit");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method(), Method::GET);
    assert_eq!(requests[0].uri().path(), TARGET_PATH, "the version is asked for at the bucket of the replica");
    assert!(requests[0].uri().query().unwrap().contains("tagging"), "the request is a tagging read");
    assert!(requests[0].uri().query().unwrap().contains(&format!("versionId={VERSION}")), "of exactly this version");
    assert_eq!(requests[0].headers()["x-s3lite-source-proxy-request"], "true", "the replica is told that this node proxies the read");
}

#[tokio::test]
async fn a_replica_that_does_not_hold_the_version_answers_with_its_absence() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (target, wire) = remote(vec![missing_reply()]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE, "an absent version is not a refusal");
    assert!(found.is_none(), "there are no tags to return");
    let error = result.err.expect("the absence of the version is reported to the caller");
    assert!(is_remote_tagging_not_found(Some(&error)), "NoSuchVersion is reported as an absent version, not as a failure");
    assert_eq!(wire.take_requests().len(), 1);
}

#[tokio::test]
async fn a_replica_that_refuses_the_tagging_read_fails_the_answer_closed() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (target, wire) = remote(vec![refused_reply()]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE, "the caller is allowed to learn that a replica could not be read");
    assert!(found.is_none(), "no tags are returned when a replica could not be read");
    let error = result.err.expect("the refusal of the replica is kept for the caller");
    assert!(!is_remote_tagging_not_found(Some(&error)), "a refusal is not an absent version");
    assert_eq!(crate::s3_client::to_error_response(&error).code, "AccessDenied");
    assert_eq!(wire.take_requests().len(), 1, "the refusal is not retried");
}

#[tokio::test]
async fn a_caller_that_may_not_read_the_tags_never_sees_the_answer_of_a_replica() {
    let (app, registry) = node(ALLOW_OBJECT_ONLY);
    let (target, wire) = remote(vec![refused_reply()]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_ACCESS_DENIED, "the read of the object does not grant the read of its tags");
    assert!(found.is_none());
    assert!(result.err.is_none(), "the failure of the replica is not disclosed to a caller that may not read the tags");
    assert_eq!(wire.take_requests().len(), 1);
}

#[tokio::test]
async fn the_tags_a_policy_takes_back_are_not_returned_although_the_replica_answered() {
    let (app, registry) = node(DENY_AUDIT_TAGS);
    let (target, wire) = remote(vec![tags_reply()]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(""), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_ACCESS_DENIED, "the tags of the replica are not for this caller");
    assert!(found.is_none());
    assert!(result.err.is_none());
    assert_eq!(wire.take_requests().len(), 1, "the replica was read before the answer was refused");
}

#[tokio::test]
async fn a_replica_that_lags_behind_does_not_fail_the_read_of_the_one_that_has_the_version() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (holding, wire) = remote(vec![tags_reply()]);
    let (lagging, other_wire) = remote(vec![missing_reply()]);
    registered(&registry, ARN, holding);
    registered(&registry, OTHER, lagging);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN, OTHER]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE);
    assert!(result.err.is_none(), "a replica that has not caught up is not an error");
    assert_eq!(found.expect("the replica that holds the version answered").string(), "team=audit");
    assert_eq!(wire.take_requests().len(), 1);
    assert_eq!(other_wire.take_requests().len(), 1);
}
#[tokio::test]
async fn the_new_tags_are_written_only_to_the_replica_that_answered_the_read() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (holding, wire) = remote(vec![tags_reply(), written_reply()]);
    let (lagging, other_wire) = remote(vec![missing_reply()]);
    registered(&registry, ARN, holding);
    registered(&registry, OTHER, lagging);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN, OTHER]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (result, code) = proxy_tagging_to_rep_target(&auth, &request, Some(&new_tags()), &head, policy::PUT_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE);
    assert!(result.err.is_none(), "one replica took the tags");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2, "the replica that was read is written to as well");
    assert_eq!(requests[1].method(), Method::PUT);
    assert!(requests[1].uri().query().unwrap().contains("tagging"), "the write is a tagging write");
    assert!(std::str::from_utf8(requests[1].body()).unwrap().contains("<Key>team</Key>"), "the tags travel as the tagging document");
    assert_eq!(other_wire.take_requests().len(), 1, "the replica without the version is not written to");
}

#[tokio::test]
async fn a_tagging_write_that_every_replica_refuses_keeps_the_last_refusal() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (target, wire) = remote(vec![tags_reply(), refused_reply()]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (result, code) = proxy_tagging_to_rep_target(&auth, &request, Some(&new_tags()), &head, policy::PUT_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE, "the caller was allowed to try");
    let error = result.err.expect("the refusal of the only writable replica is reported");
    assert_eq!(crate::s3_client::to_error_response(&error).code, "AccessDenied");
    assert_eq!(wire.take_requests().len(), 2);
}

#[tokio::test]
async fn taking_the_tags_away_removes_them_at_the_replica() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (target, wire) = remote(vec![tags_reply(), written_reply()]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (result, code) = proxy_tagging_to_rep_target(&auth, &request, None, &head, policy::DELETE_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE);
    assert!(result.err.is_none());
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].method(), Method::DELETE, "no tags means the tags are removed at the replica");
    assert!(requests[1].body().is_empty(), "the removal carries no tagging document");
}

#[tokio::test]
async fn a_request_that_was_itself_proxied_is_never_proxied_on_again() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (target, wire) = remote(vec![]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (ObjectOptions { proxy_request: true, ..Default::default() }, bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;
    assert_eq!(code, ERR_NONE);
    assert!(found.is_none(), "the answer of a replica is not fetched a second time");
    assert!(result.err.is_none());

    let (result, code) = proxy_tagging_to_rep_target(&auth, &request, Some(&new_tags()), &head, policy::PUT_OBJECT_TAGGING_ACTION).await;
    assert_eq!(code, ERR_NONE);
    assert!(result.err.is_none(), "the tags are not written to the replica a second time either");

    let opts = ObjectOptions { proxy_header_set: true, ..Default::default() };
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };
    let (found, _, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;
    assert_eq!(code, ERR_NONE);
    assert!(found.is_none());
    assert_eq!(wire.take_requests().len(), 0, "no request at all reached the replica");
}

#[tokio::test]
async fn a_bucket_whose_replicas_are_down_or_may_not_be_proxied_has_no_one_to_ask() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (down, down_wire) = planned(vec![]);
    let endpoint = down.endpoint_url();
    registered(&registry, ARN, down);
    app.repl.bucket_target_sys.is_offline(&endpoint);
    tokio::task::yield_now().await;
    app.repl.bucket_target_sys.mark_offline(&endpoint);
    assert!(app.repl.bucket_target_sys.is_offline(&endpoint), "the replica of the bucket is down");
    let (silent, silent_wire) = planned(vec![]);
    registered(&registry, OTHER, TargetClient { disable_proxy: true, arn: OTHER.into(), ..silent });
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(""), bucket_targets(&[ARN, OTHER]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE, "the caller may still learn that this node had no replica to ask");
    assert!(found.is_none());
    let error = result.err.expect("the node says that it had no replica to ask");
    assert!(error.to_string().contains("no available remote replication target"), "{error}");
    assert_eq!(down_wire.take_requests().len(), 0, "a replica known to be down is not asked");
    assert_eq!(silent_wire.take_requests().len(), 0, "a replica with proxying disabled is not asked");
}

#[tokio::test]
async fn a_replica_that_is_down_is_skipped_and_the_one_that_is_up_answers() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (down, down_wire) = planned(vec![]);
    let endpoint = down.endpoint_url();
    registered(&registry, ARN, down);
    app.repl.bucket_target_sys.is_offline(&endpoint);
    tokio::task::yield_now().await;
    app.repl.bucket_target_sys.mark_offline(&endpoint);
    let (up, up_wire) = planned_at("other.example.test", OTHER, vec![Ok(tags_reply())]);
    registered(&registry, OTHER, up);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(""), bucket_targets(&[ARN, OTHER]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (found, result, code) = proxy_get_tagging_to_rep_target(&auth, &request, &head, policy::GET_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE);
    assert!(result.err.is_none(), "one reachable replica is enough");
    assert_eq!(found.expect("the replica that is up answered").string(), "team=audit");
    assert_eq!(down_wire.take_requests().len(), 0);
    assert_eq!(up_wire.take_requests().len(), 1);
}

/// The caller is authorized for the write of the tags before any replica is touched for it: a caller
/// that may not write the tags of the version has them written nowhere, although a replica was read.

#[tokio::test]
async fn a_caller_that_may_not_write_the_tags_never_has_them_written_at_a_replica() {
    let (app, registry) = node(ALLOW_OBJECT_ONLY);
    let (target, wire) = remote(vec![tags_reply()]);
    registered(&registry, ARN, target);
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (result, code) = proxy_tagging_to_rep_target(&auth, &request, Some(&new_tags()), &head, policy::PUT_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_ACCESS_DENIED, "the read of the object does not grant the write of its tags");
    assert!(result.err.is_none(), "the replica that was read is not disclosed to a caller that may not write the tags");
    let requests = wire.take_requests();
    assert_eq!(requests.len(), 1, "the replica is read before the write is refused");
    assert_eq!(requests[0].method(), Method::GET, "no tagging document is ever sent to the replica");
}

/// The tags of a version this node does not have cannot be written when no replica can be asked:
/// the caller learns that, and nothing is attempted at the replica that is down.
#[tokio::test]
async fn a_tagging_write_with_no_replica_to_ask_writes_nothing_and_says_so() {
    let (app, registry) = node(ALLOW_TAGGING);
    let (down, down_wire) = planned(vec![]);
    let endpoint = down.endpoint_url();
    registered(&registry, ARN, down);
    app.repl.bucket_target_sys.is_offline(&endpoint);
    tokio::task::yield_now().await;
    app.repl.bucket_target_sys.mark_offline(&endpoint);
    assert!(app.repl.bucket_target_sys.is_offline(&endpoint), "the only replica of the bucket is down");
    let (ctx, head, auth) = caller(app);
    let (opts, targets) = (options(VERSION), bucket_targets(&[ARN]));
    let request = ProxyRequest { ctx: &ctx, bucket: SOURCE, object: OBJECT, options: &opts, targets: &targets };

    let (result, code) = proxy_tagging_to_rep_target(&auth, &request, Some(&new_tags()), &head, policy::PUT_OBJECT_TAGGING_ACTION).await;

    assert_eq!(code, ERR_NONE, "the caller may write the tags of this object");
    let error = result.err.expect("the node says that it had no replica to ask");
    assert!(error.to_string().contains("no available remote replication target"), "{error}");
    assert_eq!(down_wire.take_requests().len(), 0, "a replica known to be down is never asked");
}
