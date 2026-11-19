//! The site RPC as a peer sees it: who may call what, and how failures reach the caller.
use crate::fixture::{Linked, linked, rpc};
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::AddOrUpdateUserReq;
use s3lite_services::cmd::site_rpc_backend::{action_of, status_of};
use s3lite_services::cmd::{AppState, ERR_ACCESS_DENIED, ERR_INTERNAL_ERROR, ERR_NO_SUCH_BUCKET, ERR_SERVER_NOT_INITIALIZED, SRError, SrDeps};
use s3lite_services::cmd::site_rpc_backend::SiteRpc;
use s3lite_sitepb::{Perm, SiteBackend, pb};
use s3lite_testkit::site_pair::SiteNode;
use tonic::Code;

fn client_as(site: &SiteNode, access_key: &str, secret_key: &str) -> s3lite_sitepb::Rpc {
    let host_port = site.endpoint().trim_start_matches("http://").to_string();
    s3lite_sitepb::dial(&host_port, false, None, access_key, secret_key).unwrap()
}

async fn user_with_policy(site: &SiteNode, access_key: &str, actions: &str) {
    let iam = &site.server.app.iam.iam_sys;
    let document = format!(r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Action":[{actions}],"Resource":["arn:aws:s3:::*"]}}]}}"#);
    let policy = s3lite_services::cmd::parse_policy_strict_bytes(document.as_bytes()).unwrap();
    let policy_name = format!("policy-{access_key}");
    iam.set_policy(&Ctx::background(), &policy_name, policy).await.unwrap();
    let request = AddOrUpdateUserReq { secret_key: "user-secret-key".to_string(), status: "enabled".to_string().into(), policy: policy_name, ..Default::default() };
    iam.create_user(&Ctx::background(), access_key, request).await.unwrap();
    let key = s3lite_services::cmd::MappedPolicyKey { name: access_key, user_type: s3lite_services::cmd::REG_USER, is_group: false };
    iam.policy_db_set(&Ctx::background(), key, &format!("policy-{access_key}")).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_account_or_a_wrong_secret_is_refused() {
    let Linked { second, .. } = linked("rpc-auth").await;
    let stranger = client_as(&second, "nobody", "no-secret-at-all").info(pb::Empty {}).await.unwrap_err();
    assert_eq!(stranger.code(), Code::Unauthenticated);
    let wrong = client_as(&second, "rootaccesskey", "wrong-secret-key-123").info(pb::Empty {}).await.unwrap_err();
    assert_eq!(wrong.code(), Code::Unauthenticated);
    let root = rpc(&second).info(pb::Empty {}).await.unwrap().into_inner();
    assert_eq!(root.deployment_id, second.server.app.rt.deployment_id());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_may_only_call_what_its_policy_allows() {
    let Linked { second, .. } = linked("rpc-perm").await;
    user_with_policy(&second, "info-only", r#""admin:ServerInfo""#).await;
    let caller = client_as(&second, "info-only", "user-secret-key");
    assert!(caller.clone().info(pb::Empty {}).await.is_ok());
    let refused = caller.clone().idp_settings(pb::Empty {}).await.unwrap_err();
    assert_eq!(refused.code(), Code::Unauthenticated);
    user_with_policy(&second, "nothing", r#""s3:GetObject""#).await;
    let none = client_as(&second, "nothing", "user-secret-key").info(pb::Empty {}).await.unwrap_err();
    assert_eq!(none.code(), Code::Unauthenticated);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disabled_account_is_refused() {
    let Linked { second, .. } = linked("rpc-disabled").await;
    user_with_policy(&second, "sleeper", r#""admin:*""#).await;
    second.server.app.iam.iam_sys.set_user_status(&Ctx::background(), "sleeper", "disabled".to_string().into()).await.unwrap();
    let error = client_as(&second, "sleeper", "user-secret-key").info(pb::Empty {}).await.unwrap_err();
    assert_eq!(error.code(), Code::Unauthenticated);
}

#[test]
fn every_call_needs_the_admin_action_of_the_operation() {
    let actions: Vec<String> = [Perm::ServerInfo, Perm::Add, Perm::Operation, Perm::Remove, Perm::Info].into_iter().map(|perm| format!("{:?}", action_of(perm))).collect();
    let distinct: std::collections::HashSet<&String> = actions.iter().collect();
    assert_eq!(distinct.len(), 5, "{actions:?}");
}

#[test]
fn an_error_becomes_the_status_of_its_class() {
    let failure = |code| status_of(&anyhow::Error::new(SRError { cause: std::sync::Arc::new(anyhow::anyhow!("failed")), code }));
    assert_eq!(failure(ERR_ACCESS_DENIED).code(), Code::PermissionDenied);
    assert_eq!(failure(ERR_NO_SUCH_BUCKET).code(), Code::NotFound);
    assert_eq!(failure(ERR_SERVER_NOT_INITIALIZED).code(), Code::Unavailable);
    assert_eq!(failure(ERR_INTERNAL_ERROR).code(), Code::Internal);
    let invalid = status_of(&s3lite_services::cmd::err_sr_invalid_request(anyhow::anyhow!("bad request")));
    assert_eq!(invalid.code(), Code::InvalidArgument);
    assert!(invalid.message().contains("bad request"), "{invalid:?}");
}

async fn revisions(site: &SiteNode, batch: serde_json::Value) -> Result<pb::IamRevisionsReply, tonic::Status> {
    let request = pb::IamRevisionsRequest { batch_json: serde_json::to_vec(&batch).unwrap().into() };
    rpc(site).iam_revisions(request).await.map(tonic::Response::into_inner)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_answers_a_status_request_with_its_iam_revision() {
    let Linked { second, .. } = linked("rpc-revision").await;
    let status = rpc(&second).iam_revisions(pb::IamRevisionsRequest::default()).await.unwrap().into_inner();
    assert_eq!(status.version, 1);
    assert!(!status.node.is_empty() && !status.instance.is_empty() && !status.digest.is_empty(), "{status:?}");
    assert!(status.errors.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_peer_refuses_a_malformed_revision_batch() {
    let Linked { second, .. } = linked("rpc-batch").await;
    let item = serde_json::json!({"type": "policy", "name": "reader"});
    let broken = rpc(&second).iam_revisions(pb::IamRevisionsRequest { batch_json: b"{".to_vec().into() }).await.unwrap_err();
    assert_eq!(broken.code(), Code::InvalidArgument);
    let wrong_version = revisions(&second, serde_json::json!({"version": 99, "items": [item.clone()]})).await.unwrap_err();
    assert_eq!(wrong_version.code(), Code::InvalidArgument);
    let empty = revisions(&second, serde_json::json!({"version": 1, "items": []})).await.unwrap_err();
    assert_eq!(empty.code(), Code::InvalidArgument);
    let too_many = revisions(&second, serde_json::json!({"version": 1, "items": vec![item; 129]})).await.unwrap_err();
    assert_eq!(too_many.code(), Code::InvalidArgument);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_of_a_batch_that_fails_is_named_in_the_reply() {
    let Linked { second, .. } = linked("rpc-item").await;
    let batch = serde_json::json!({"version": 1, "items": [{"type": "no-such-kind", "name": "x"}]});
    let reply = revisions(&second, batch).await.unwrap();
    assert_eq!(reply.errors.len(), 1);
    assert!(reply.errors[0].starts_with("item 0 (no-such-kind)"), "{:?}", reply.errors);
}

fn bare_app() -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.repl.site_replication_sys.set_deps(SrDeps::of(app));
    app
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_an_object_layer_answers_that_it_is_not_initialized() {
    let app = bare_app();
    let backend = SiteRpc { app };
    assert_eq!(backend.bucket_op(pb::BucketOpRequest::default()).await.unwrap_err().code(), Code::Unavailable);
    assert_eq!(backend.remove_peer(pb::RemoveRequest::default()).await.unwrap_err().code(), Code::Unavailable);
    assert_eq!(backend.meta_info(pb::MetaInfoRequest::default()).await.unwrap_err().code(), Code::Unavailable);
    let listed = app.repl.site_replication_sys.list_buckets().await.unwrap_err();
    assert!(listed.to_string().contains("object layer not ready"), "{listed}");
}
