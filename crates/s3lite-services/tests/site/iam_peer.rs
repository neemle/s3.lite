//! What a site does with the IAM items its peers send: the items are built by hand and sent over the RPC.
use crate::fixture::{Linked, linked, rpc};
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, AddOrUpdateUserReq, GroupAddRemove, SRGroupInfo, SRIAMItem, SRIAMUser, SRPolicyMapping, SRSTSCredential, SRSvcAccChange, SRSvcAccCreate, SRSvcAccDelete, SRSvcAccUpdate};
use s3lite_services::cmd::NewServiceAccountOpts;
use s3lite_sitepb::pb;
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;
use tonic::{Code, Status};

const READ_POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
const WRITE_POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:PutObject"],"Resource":["arn:aws:s3:::*"]}]}"#;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_unix(secs, 0).unwrap()
}

async fn send(site: &SiteNode, item: SRIAMItem) -> Result<(), Status> {
    let document = pb::Document { json: serde_json::to_vec(&item).unwrap().into() };
    rpc(site).replicate_iam_item(document).await.map(drop)
}

fn item(type_: &str, updated_at: Timestamp) -> SRIAMItem {
    SRIAMItem { type_: type_.to_string(), updated_at, ..Default::default() }
}

fn policy_item(name: &str, document: &[u8], updated_at: Timestamp) -> SRIAMItem {
    SRIAMItem { name: name.to_string(), policy: document.to_vec(), ..item(admin_types::SRIAM_ITEM_POLICY, updated_at) }
}

fn user_item(access_key: &str, request: Option<AddOrUpdateUserReq>, delete: bool, updated_at: Timestamp) -> SRIAMItem {
    let user = SRIAMUser { access_key: access_key.to_string(), is_delete_req: delete, user_req: request };
    SRIAMItem { iam_user: Some(user), ..item(admin_types::SRIAM_ITEM_IAM_USER, updated_at) }
}

fn enabled(secret_key: &str) -> AddOrUpdateUserReq {
    AddOrUpdateUserReq { secret_key: secret_key.to_string(), status: "enabled".to_string().into(), ..Default::default() }
}

fn group_item(group: &str, members: &[&str], status: &str, is_remove: bool, updated_at: Timestamp) -> SRIAMItem {
    let update_req = GroupAddRemove { group: group.to_string(), members: members.iter().map(|member| (*member).to_string()).collect(), status: status.to_string().into(), is_remove };
    SRIAMItem { group_info: Some(SRGroupInfo { update_req }), ..item(admin_types::SRIAM_ITEM_GROUP_INFO, updated_at) }
}

fn policy_text(site: &SiteNode, name: &str) -> String {
    String::from_utf8_lossy(&site.server.app.iam.iam_sys.info_policy(name).unwrap().policy).to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_is_stored_replaced_and_dropped_but_not_by_an_older_item() {
    let Linked { second, .. } = linked("peer-policy").await;
    send(&second, policy_item("reader", READ_POLICY, at(2_000))).await.unwrap();
    assert!(policy_text(&second, "reader").contains("s3:GetObject"));
    send(&second, policy_item("reader", WRITE_POLICY, at(1_000))).await.unwrap();
    assert!(policy_text(&second, "reader").contains("s3:GetObject"), "an older item changes nothing");
    send(&second, policy_item("reader", WRITE_POLICY, at(3_000))).await.unwrap();
    assert!(policy_text(&second, "reader").contains("s3:PutObject"));
    send(&second, policy_item("reader", b"null", at(4_000))).await.unwrap();
    assert!(second.server.app.iam.iam_sys.info_policy("reader").is_err());
    send(&second, policy_item("other", READ_POLICY, at(5_000))).await.unwrap();
    send(&second, policy_item("other", b"", at(6_000))).await.unwrap();
    assert!(second.server.app.iam.iam_sys.info_policy("other").is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_that_does_not_parse_is_refused() {
    let Linked { second, .. } = linked("peer-policy-bad").await;
    let error = send(&second, policy_item("broken", b"[1,2]", at(2_000))).await.unwrap_err();
    assert_ne!(error.code(), Code::Ok);
    assert!(second.server.app.iam.iam_sys.info_policy("broken").is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_user_is_created_its_status_changed_and_deleted_unless_the_item_is_older() {
    let Linked { second, .. } = linked("peer-user").await;
    let ctx = Ctx::background();
    let iam = &second.server.app.iam.iam_sys;
    send(&second, user_item("alice-key", Some(enabled("alice-secret-key")), false, at(2_000))).await.unwrap();
    assert!(iam.get_user_info(&ctx, "alice-key").await.is_ok());
    let disable = AddOrUpdateUserReq { status: "disabled".to_string().into(), ..Default::default() };
    send(&second, user_item("alice-key", Some(disable.clone()), false, at(3_000))).await.unwrap();
    assert_eq!(iam.get_user_info(&ctx, "alice-key").await.unwrap().status.to_string(), "disabled");
    send(&second, user_item("alice-key", Some(enabled("alice-secret-key")), false, at(1_000))).await.unwrap();
    assert_eq!(iam.get_user_info(&ctx, "alice-key").await.unwrap().status.to_string(), "disabled", "an older item changes nothing");
    send(&second, user_item("alice-key", None, true, at(4_000))).await.unwrap();
    assert!(iam.get_user_info(&ctx, "alice-key").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_item_for_a_user_needs_the_user() {
    let Linked { second, .. } = linked("peer-user-bad").await;
    let none = send(&second, item(admin_types::SRIAM_ITEM_IAM_USER, at(2_000))).await.unwrap_err();
    assert_eq!(none.code(), Code::InvalidArgument);
    let no_request = send(&second, user_item("alice-key", None, false, at(2_000))).await.unwrap_err();
    assert_eq!(no_request.code(), Code::InvalidArgument);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_gets_members_a_status_and_loses_them_again() {
    let Linked { second, .. } = linked("peer-group").await;
    let iam = &second.server.app.iam.iam_sys;
    send(&second, user_item("alice-key", Some(enabled("alice-secret-key")), false, at(1_000))).await.unwrap();
    send(&second, group_item("devs", &["alice-key"], "enabled", false, at(2_000))).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().members, ["alice-key"]);
    send(&second, group_item("devs", &[], "disabled", false, at(3_000))).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().status, "disabled");
    send(&second, group_item("devs", &["alice-key"], "enabled", false, at(1_500))).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().status, "disabled", "an older item changes nothing");
    send(&second, group_item("devs", &["alice-key"], "", true, at(4_000))).await.unwrap();
    assert!(iam.get_group_description("devs").await.unwrap().members.is_empty());
    send(&second, group_item("devs", &[], "", true, at(5_000))).await.unwrap();
    send(&second, group_item("missing", &[], "", true, at(6_000))).await.unwrap();
    let none = send(&second, item(admin_types::SRIAM_ITEM_GROUP_INFO, at(7_000))).await.unwrap_err();
    assert_eq!(none.code(), Code::InvalidArgument);
}

fn svc_item(change: SRSvcAccChange, updated_at: Timestamp) -> SRIAMItem {
    SRIAMItem { svc_acc_change: Some(change), ..item(admin_types::SRIAM_ITEM_SVC_ACC, updated_at) }
}

fn svc_create(access_key: &str, policy: &[u8]) -> SRSvcAccCreate {
    SRSvcAccCreate { parent: "alice-key".to_string(), access_key: access_key.to_string(), secret_key: "alice-svc-secret".to_string(), status: "on".to_string(), session_policy: policy.to_vec(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_is_created_updated_and_deleted_unless_the_item_is_older() {
    let Linked { second, .. } = linked("peer-svc").await;
    let ctx = Ctx::background();
    let iam = &second.server.app.iam.iam_sys;
    send(&second, user_item("alice-key", Some(enabled("alice-secret-key")), false, at(1_000))).await.unwrap();
    send(&second, svc_item(SRSvcAccChange { create: Some(svc_create("alice-svc", READ_POLICY)), ..Default::default() }, at(2_000))).await.unwrap();
    assert!(iam.get_service_account(&ctx, "alice-svc").await.unwrap().1.is_some(), "the session policy is kept");
    let update = SRSvcAccUpdate { access_key: "alice-svc".to_string(), name: "renamed".to_string(), description: "for tests".to_string(), session_policy: b"null".to_vec(), ..Default::default() };
    send(&second, svc_item(SRSvcAccChange { update: Some(update.clone()), ..Default::default() }, at(3_000))).await.unwrap();
    let (renamed, policy) = iam.get_service_account(&ctx, "alice-svc").await.unwrap();
    assert!(policy.is_some(), "a null session policy leaves the policy as it is");
    assert_eq!((renamed.name.as_str(), renamed.description.as_str()), ("renamed", "for tests"));
    let older = SRSvcAccUpdate { name: "older".to_string(), ..update };
    send(&second, svc_item(SRSvcAccChange { update: Some(older), ..Default::default() }, at(1_500))).await.unwrap();
    let older_create = svc_create("alice-svc", WRITE_POLICY);
    send(&second, svc_item(SRSvcAccChange { create: Some(older_create), ..Default::default() }, at(1_600))).await.unwrap();
    let delete = SRSvcAccDelete { access_key: "alice-svc".to_string() };
    send(&second, svc_item(SRSvcAccChange { delete: Some(delete.clone()), ..Default::default() }, at(1_700))).await.unwrap();
    assert!(iam.get_service_account(&ctx, "alice-svc").await.is_ok(), "an older delete changes nothing");
    send(&second, svc_item(SRSvcAccChange { delete: Some(delete), ..Default::default() }, at(4_000))).await.unwrap();
    assert!(iam.get_service_account(&ctx, "alice-svc").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_change_needs_a_change_and_a_session_policy_that_parses() {
    let Linked { second, .. } = linked("peer-svc-bad").await;
    let none = send(&second, item(admin_types::SRIAM_ITEM_SVC_ACC, at(2_000))).await.unwrap_err();
    assert_eq!(none.code(), Code::InvalidArgument);
    send(&second, svc_item(SRSvcAccChange::default(), at(2_000))).await.unwrap();
    let bad = svc_create("alice-svc", b"[1]");
    assert!(send(&second, svc_item(SRSvcAccChange { create: Some(bad), ..Default::default() }, at(2_000))).await.is_err());
    let bad_update = SRSvcAccUpdate { access_key: "alice-svc".to_string(), session_policy: b"[1]".to_vec(), ..Default::default() };
    assert!(send(&second, svc_item(SRSvcAccChange { update: Some(bad_update), ..Default::default() }, at(2_000))).await.is_err());
}

fn mapping_item(name: &str, policy: &str, is_group: bool, updated_at: Timestamp) -> SRIAMItem {
    let mapping = SRPolicyMapping { user_or_group: name.to_string(), user_type: 0, is_group, policy: policy.to_string(), ..Default::default() };
    SRIAMItem { policy_mapping: Some(mapping), ..item(admin_types::SRIAM_ITEM_POLICY_MAPPING, updated_at) }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_mapping_is_set_and_removed() {
    let Linked { second, .. } = linked("peer-mapping").await;
    let iam = &second.server.app.iam.iam_sys;
    send(&second, policy_item("reader", READ_POLICY, at(1_000))).await.unwrap();
    send(&second, user_item("alice-key", Some(enabled("alice-secret-key")), false, at(1_000))).await.unwrap();
    send(&second, mapping_item("alice-key", "reader", false, at(2_000))).await.unwrap();
    assert_eq!(iam.get_user_info(&Ctx::background(), "alice-key").await.unwrap().policy_name, "reader");
    send(&second, mapping_item("alice-key", "", false, at(3_000))).await.unwrap();
    assert_eq!(iam.get_user_info(&Ctx::background(), "alice-key").await.unwrap().policy_name, "");
    send(&second, group_item("devs", &["alice-key"], "enabled", false, at(1_000))).await.unwrap();
    send(&second, mapping_item("devs", "reader", true, at(2_000))).await.unwrap();
    assert_eq!(iam.get_group_description("devs").await.unwrap().policy, "reader");
    let none = send(&second, item(admin_types::SRIAM_ITEM_POLICY_MAPPING, at(2_000))).await.unwrap_err();
    assert_eq!(none.code(), Code::InvalidArgument);
}

async fn sts_credential(site: &SiteNode, parent: &str, expires_in_secs: i64) -> SRSTSCredential {
    let ctx = Ctx::background();
    let (replicator, _) = site.server.app.iam.iam_sys.check_key(&ctx, "site-replicator-0").await.unwrap();
    let replicator = replicator.credentials;
    let expires = Timestamp::now().unix() + expires_in_secs;
    let mut claims = serde_json::Map::new();
    claims.insert("exp".to_string(), serde_json::json!(expires));
    claims.insert("parent".to_string(), serde_json::json!(parent));
    let credentials = s3lite_services::internal::auth::get_new_credentials_with_metadata(&mut claims, &replicator.secret_key).unwrap();
    SRSTSCredential { access_key: credentials.access_key, secret_key: credentials.secret_key, session_token: credentials.session_token, parent_user: parent.to_string(), parent_policy_mapping: String::new() }
}

fn sts_item(credential: Option<SRSTSCredential>, updated_at: Timestamp) -> SRIAMItem {
    SRIAMItem { sts_credential: credential, ..item(admin_types::SRIAM_ITEM_STS_ACC, updated_at) }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_credential_is_replicated_when_its_token_is_valid() {
    let Linked { second, .. } = linked("peer-sts").await;
    send(&second, user_item("alice-key", Some(enabled("alice-secret-key")), false, at(1_000))).await.unwrap();
    let credential = sts_credential(&second, "alice-key", 3_600).await;
    send(&second, sts_item(Some(credential.clone()), at(2_000))).await.unwrap();
    let (stored, _) = second.server.app.iam.iam_sys.get_temporary_account(&Ctx::background(), &credential.access_key).await.unwrap();
    assert_eq!(stored.parent_user, "alice-key");
    send(&second, sts_item(Some(credential), at(1_500))).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_credential_with_a_foreign_token_is_refused() {
    let Linked { second, .. } = linked("peer-sts-bad").await;
    let none = send(&second, sts_item(None, at(2_000))).await.unwrap_err();
    assert_eq!(none.code(), Code::InvalidArgument);
    let forged = SRSTSCredential { access_key: "temp-key".to_string(), secret_key: "temp-secret-key".to_string(), session_token: "not.a.token".to_string(), parent_user: "alice-key".to_string(), parent_policy_mapping: String::new() };
    assert!(send(&second, sts_item(Some(forged), at(2_000))).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_made_on_the_peer_survives_an_item_without_its_changes() {
    let Linked { second, .. } = linked("peer-svc-keep").await;
    let iam = &second.server.app.iam.iam_sys;
    let ctx = Ctx::background();
    send(&second, user_item("alice-key", Some(enabled("alice-secret-key")), false, at(1_000))).await.unwrap();
    let options = NewServiceAccountOpts { access_key: "alice-svc".to_string(), secret_key: "alice-svc-secret".to_string(), ..Default::default() };
    iam.new_service_account(&ctx, "alice-key", Vec::new(), options).await.unwrap();
    send(&second, svc_item(SRSvcAccChange::default(), at(2_000))).await.unwrap();
    assert!(iam.get_service_account(&ctx, "alice-svc").await.is_ok());
}
